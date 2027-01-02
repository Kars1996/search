use std::fs;
use std::io;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::{Arc, RwLock, RwLockReadGuard};
use std::thread;
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures::future::select;
use gpui::{App, AppContext, AsyncApp, Entity, WeakEntity};
use marker_engine::{Index, Place, Rule, scan};

use crate::settings::{self, Settings};

/// How often to look for changes while you look at the list, and while you don't.
const WATCHED: Duration = Duration::from_secs(1);
const UNWATCHED: Duration = Duration::from_secs(30);

/// The least time between two readings of a drive without a journal.
const BETWEEN_READS: Duration = Duration::from_secs(10 * 60);

/// Well below the 32 MB of changes that Windows keeps on a drive by default.
const SAVE_AFTER: u64 = 16 << 20;

/// In place of how much of the journals the saved list has. It is far from any real number.
const UNSAVED: u64 = u64::MAX;

#[derive(Clone, Default)]
pub struct Files(Arc<RwLock<Index>>);

impl Files {
    fn new(index: Index) -> Files {
        Files(Arc::new(RwLock::new(index)))
    }

    pub fn read(&self) -> RwLockReadGuard<'_, Index> {
        self.0.read().unwrap_or_else(|lock| lock.into_inner())
    }

    pub fn is_same(&self, other: &Files) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    fn change<T>(&self, change: impl FnOnce(&mut Index) -> T) -> T {
        // A waiting writer holds up new readers, and one of those draws the window. So this only
        // takes the lock when no search has it.
        loop {
            if let Ok(mut index) = self.0.try_write() {
                return change(&mut index);
            }
            thread::sleep(Duration::from_millis(2));
        }
    }
}

#[derive(Clone)]
struct Wanted {
    drives: Vec<PathBuf>,
    rules: Vec<Rule>,
}

impl Wanted {
    fn now(cx: &App) -> Wanted {
        let settings = Settings::get(cx);
        let mut rules = settings.rules.clone();
        rules.push(Rule::new("$Recycle.Bin", Place::Skip));
        Wanted {
            drives: settings.drives(),
            rules,
        }
    }
}

enum Outcome {
    Same,
    Changed,
    /// The settings or the drives are different, so everything has to be read.
    Outdated,
}

pub struct Library {
    files: Files,
    is_reading: bool,
    is_watched: bool,
    hurry: UnboundedSender<()>,
    /// How much of the journals the saved list has, once there is one.
    saved: Option<u64>,
}

impl Library {
    pub fn open(cx: &mut App) -> Entity<Library> {
        cx.new(|cx| {
            let (hurry, hurried) = unbounded();
            cx.spawn(async move |library, cx| {
                // It only fails when the library is gone, and then there is nothing to follow.
                let _ = follow(library, hurried, cx).await;
            })
            .detach();
            cx.observe_global::<Settings>(|library: &mut Library, _| {
                let _ = library.hurry.unbounded_send(());
            })
            .detach();
            cx.on_app_quit(|library, _| {
                library.save_changes();
                async {}
            })
            .detach();
            Library {
                files: Files::default(),
                is_reading: true,
                is_watched: false,
                hurry,
                saved: None,
            }
        })
    }

    pub fn files(&self) -> &Files {
        &self.files
    }

    pub fn is_reading(&self) -> bool {
        self.is_reading
    }

    pub fn watch(&mut self, is_watched: bool) {
        self.is_watched = is_watched;
        if is_watched {
            let _ = self.hurry.unbounded_send(());
        }
    }

    fn save_changes(&self) {
        let index = self.files.read();
        if self
            .saved
            .is_some_and(|saved| saved != index.journal_read())
        {
            report(save(&index));
        }
    }
}

async fn follow(
    library: WeakEntity<Library>,
    mut hurried: UnboundedReceiver<()>,
    cx: &mut AsyncApp,
) -> gpui::Result<()> {
    let wanted = cx.update(|cx| Wanted::now(cx));
    let saved = cx.background_spawn(async { load() }).await;
    let has_saved = saved.is_some();
    let first = match saved {
        Some(index) => index,
        None => cx.background_spawn(async { read_home(wanted.rules) }).await,
    };
    library.update(cx, |library, cx| {
        library.saved = has_saved.then(|| first.journal_read());
        library.files = Files::new(first);
        library.is_reading = !has_saved;
        cx.notify();
    })?;

    let mut last_read: Option<Instant> = None;
    loop {
        let files = library.read_with(cx, |library, _| library.files.clone())?;
        let wanted = cx.update(|cx| Wanted::now(cx));
        let outcome = {
            let (files, wanted) = (files.clone(), wanted.clone());
            cx.background_spawn(async move { catch_up(&files, &wanted) })
                .await
        };
        match outcome {
            Outcome::Same => {}
            Outcome::Changed => library.update(cx, |_, cx| cx.notify())?,
            Outcome::Outdated => {
                library.update(cx, |library, cx| {
                    library.is_reading = true;
                    cx.notify();
                })?;
                let index = cx
                    .background_spawn(async move { read_folders(&wanted.drives, &wanted.rules) })
                    .await;
                last_read = Some(Instant::now());
                library.update(cx, |library, cx| {
                    library.files = Files::new(index);
                    library.is_reading = false;
                    library.saved = Some(UNSAVED);
                    cx.notify();
                })?;
                continue;
            }
        }

        let is_watched = library.read_with(cx, |library, _| library.is_watched)?;
        let may_read_again = match last_read {
            Some(last) => is_watched && last.elapsed() > BETWEEN_READS,
            None => true,
        };
        if may_read_again && !files.read().has_journals() {
            // After this it only keeps up, which nobody has to wait for.
            let is_first = last_read.is_none();
            library.update(cx, |library, cx| {
                library.is_reading = is_first;
                cx.notify();
            })?;
            let files = files.clone();
            let has_changes = cx
                .background_spawn(async move { catch_up_without_journal(&files) })
                .await;
            last_read = Some(Instant::now());
            library.update(cx, |library, cx| {
                library.is_reading = false;
                if has_changes {
                    library.saved = Some(UNSAVED);
                }
                cx.notify();
            })?;
        }

        save_if_due(&library, files, cx).await?;

        let pause = if is_watched { WATCHED } else { UNWATCHED };
        let timer = pin!(cx.background_executor().timer(pause));
        select(timer, hurried.next()).await;
    }
}

/// Also loads the list again when many files in it are gone, which frees their memory.
async fn save_if_due(
    library: &WeakEntity<Library>,
    files: Files,
    cx: &mut AsyncApp,
) -> gpui::Result<()> {
    let saved = library.read_with(cx, |library, _| library.saved)?;
    let is_due =
        saved.is_some_and(|saved| files.read().journal_read().abs_diff(saved) > SAVE_AFTER);
    if !is_due {
        return Ok(());
    }
    let (read, smaller) = cx
        .background_spawn(async move {
            let index = files.read();
            let saved = save(&index);
            let may_shrink = saved.is_ok() && index.is_worn();
            report(saved);
            let smaller = may_shrink.then(load).flatten();
            (index.journal_read(), smaller)
        })
        .await;
    library.update(cx, |library, cx| {
        library.saved = Some(read);
        if let Some(smaller) = smaller {
            library.files = Files::new(smaller);
            cx.notify();
        }
    })
}

fn catch_up(files: &Files, wanted: &Wanted) -> Outcome {
    let (has_drives, has_rules) = {
        let index = files.read();
        (
            index.has_roots(&wanted.drives),
            index.is_of(&wanted.drives, &wanted.rules),
        )
    };
    if !has_drives || !has_rules && !files.change(|index| index.set_rules(&wanted.rules)) {
        return Outcome::Outdated;
    }
    let changes = files.read().changes();
    let is_same = has_rules && changes.is_empty();
    files.change(|index| index.apply(changes));
    if is_same {
        Outcome::Same
    } else {
        Outcome::Changed
    }
}

fn catch_up_without_journal(files: &Files) -> bool {
    let changes = with_half_the_cores(|| files.read().changes_without_journal());
    let has_changes = !changes.is_empty();
    files.change(|index| index.apply(changes));
    has_changes
}

/// Your own folder, to have something to find while the drives are read. AppData would slow it down.
fn read_home(mut rules: Vec<Rule>) -> Index {
    let home: Vec<PathBuf> = std::env::home_dir().into_iter().collect();
    rules.insert(0, Rule::new("AppData", Place::Skip));
    read_folders(&home, &rules)
}

fn read_folders(roots: &[PathBuf], rules: &[Rule]) -> Index {
    with_half_the_cores(|| scan(roots, rules))
}

/// Searches and other programs keep the other half.
fn with_half_the_cores<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    let cores = thread::available_parallelism().map_or(2, usize::from);
    match rayon::ThreadPoolBuilder::new()
        .num_threads(cores.div_ceil(2))
        .build()
    {
        Ok(pool) => pool.install(work),
        Err(_) => work(),
    }
}

fn saved_list() -> io::Result<PathBuf> {
    Ok(settings::folder()?.join("files.index"))
}

fn load() -> Option<Index> {
    Index::load(&saved_list().ok()?).ok()
}

fn save(index: &Index) -> io::Result<()> {
    fs::create_dir_all(settings::folder()?)?;
    index.save(&saved_list()?)
}

/// Without a saved list only the next start is slower, so Marker goes on.
fn report(saved: io::Result<()>) {
    if let Err(error) = saved {
        eprintln!("Marker can't save its list: {error}");
    }
}
