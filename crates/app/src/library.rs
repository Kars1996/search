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
use marker_engine::{Changes, Index, LostTrack, scan};

use crate::system::drives;

const SKIPPED_FOLDERS: [&str; 3] = ["node_modules", ".git", "$recycle.bin"];

/// How often to look for changes while you look at the list, and while you don't.
const WATCHED: Duration = Duration::from_secs(1);
const UNWATCHED: Duration = Duration::from_secs(30);

/// The least time between two readings of everything, for a drive whose journal keeps failing.
const BETWEEN_READS: Duration = Duration::from_secs(10 * 60);

/// Windows keeps the last 32 MB of changes on a drive. The saved list has to be newer than that.
const SAVE_AFTER: u64 = 16 << 20;

/// The index, shared between the searches and what keeps it up to date. An id stays the same file.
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

    fn apply(&self, changes: Changes) {
        // A waiting writer holds up new readers, and one of those draws the window. So this only
        // takes the lock when no search has it.
        loop {
            if let Ok(mut index) = self.0.try_write() {
                index.apply(changes);
                return;
            }
            thread::sleep(Duration::from_millis(2));
        }
    }
}

/// The list of files, and whether everything is being read.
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

    /// Follows changes closely while the list is on the screen.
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
    let saved = cx.background_spawn(async { load() }).await;
    let mut is_lost = saved.as_ref().is_none_or(|index| !index.has_journals());
    let has_saved = saved.is_some();
    let first = match saved {
        Some(index) => index,
        None => cx.background_spawn(async { read_home() }).await,
    };
    library.update(cx, |library, cx| {
        library.saved = has_saved.then(|| first.journal_read());
        library.files = Files::new(first);
        library.is_reading = is_lost;
        cx.notify();
    })?;

    let mut last_read: Option<Instant> = None;
    loop {
        let files = library.read_with(cx, |library, _| library.files.clone())?;
        if !is_lost {
            let caught_up = {
                let files = files.clone();
                cx.background_spawn(async move { catch_up(&files) }).await
            };
            match caught_up {
                Ok(true) => library.update(cx, |_, cx| cx.notify())?,
                Ok(false) => {}
                Err(LostTrack) => is_lost = true,
            }
        }
        if is_lost && last_read.is_none_or(|last| last.elapsed() > BETWEEN_READS) {
            library.update(cx, |library, cx| {
                library.is_reading = true;
                cx.notify();
            })?;
            let index = cx
                .background_spawn(async { read_folders(&drives(), &SKIPPED_FOLDERS) })
                .await;
            last_read = Some(Instant::now());
            is_lost = false;
            library.update(cx, |library, cx| {
                library.files = Files::new(index);
                library.is_reading = false;
                library.saved = Some(0);
                cx.notify();
            })?;
            continue;
        }

        let saved = library.read_with(cx, |library, _| library.saved)?;
        let is_due = saved.is_some_and(|saved| {
            let read = files.read().journal_read();
            saved == 0 || read.abs_diff(saved) > SAVE_AFTER
        });
        if is_due {
            let read = cx
                .background_spawn(async move {
                    let index = files.read();
                    report(save(&index));
                    index.journal_read()
                })
                .await;
            library.update(cx, |library, _| library.saved = Some(read))?;
        }

        let is_watched = library.read_with(cx, |library, _| library.is_watched)?;
        let pause = if is_watched { WATCHED } else { UNWATCHED };
        let timer = pin!(cx.background_executor().timer(pause));
        select(timer, hurried.next()).await;
    }
}

/// Takes in what changed, and tells whether any file is different.
fn catch_up(files: &Files) -> Result<bool, LostTrack> {
    let changes = {
        let index = files.read();
        if !index.is_of(&drives(), &SKIPPED_FOLDERS) {
            return Err(LostTrack);
        }
        index.changes()?
    };
    let is_different = !changes.is_empty();
    files.apply(changes);
    Ok(is_different)
}

/// Reads your own folder, to have something to show before everything is read. AppData is most of
/// that folder and none of what you made, so it waits.
fn read_home() -> Index {
    let home: Vec<PathBuf> = std::env::home_dir().into_iter().collect();
    let mut skip = SKIPPED_FOLDERS.to_vec();
    skip.push("AppData");
    read_folders(&home, &skip)
}

/// Uses half of the cores, so that searches and other programs keep theirs.
fn read_folders(roots: &[PathBuf], skip: &[&str]) -> Index {
    let cores = thread::available_parallelism().map_or(2, usize::from);
    match rayon::ThreadPoolBuilder::new()
        .num_threads(cores.div_ceil(2))
        .build()
    {
        Ok(pool) => pool.install(|| scan(roots, skip)),
        Err(_) => scan(roots, skip),
    }
}

fn saved_list() -> io::Result<PathBuf> {
    let folder = std::env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?;
    Ok(PathBuf::from(folder).join("Marker").join("files.index"))
}

/// The saved list, unless it is of other drives or damaged. Then a new one takes its place.
fn load() -> Option<Index> {
    let index = Index::load(&saved_list().ok()?).ok()?;
    index.is_of(&drives(), &SKIPPED_FOLDERS).then_some(index)
}

fn save(index: &Index) -> io::Result<()> {
    let path = saved_list()?;
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    index.save(&path)
}

/// Without a saved list only the next start is slower, so Marker goes on.
fn report(saved: io::Result<()>) {
    if let Err(error) = saved {
        eprintln!("Marker can't save its list: {error}");
    }
}
