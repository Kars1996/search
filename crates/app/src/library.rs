use std::path::PathBuf;
use std::sync::Arc;

use gpui::{App, AppContext, Context, Entity};
use marker_engine::{Index, scan};

use crate::system::drives;

const SKIPPED_FOLDERS: [&str; 3] = ["node_modules", ".git", "$recycle.bin"];

/// The list of files, and whether it is complete.
pub struct Library {
    index: Arc<Index>,
    is_reading: bool,
}

impl Library {
    pub fn open(cx: &mut App) -> Entity<Library> {
        cx.new(|cx| {
            Library::read(cx);
            Library {
                index: Arc::default(),
                is_reading: true,
            }
        })
    }

    pub fn index(&self) -> &Arc<Index> {
        &self.index
    }

    pub fn is_reading(&self) -> bool {
        self.is_reading
    }

    /// Reads your own folder first and then everything. AppData is most of your folder and none of
    /// what you made, so it waits.
    fn read(cx: &mut Context<Self>) {
        cx.spawn(async move |library, cx| {
            let home = std::env::home_dir().into_iter().collect();
            let mut skipped_first = SKIPPED_FOLDERS.to_vec();
            skipped_first.push("AppData");
            let steps = [
                (home, skipped_first, false),
                (drives(), SKIPPED_FOLDERS.to_vec(), true),
            ];
            for (roots, skip, is_last) in steps {
                let index = cx
                    .background_spawn(async move { read_folders(&roots, &skip) })
                    .await;
                let shown = library.update(cx, |library, cx| {
                    library.index = Arc::new(index);
                    library.is_reading = !is_last;
                    cx.notify();
                });
                if shown.is_err() {
                    return;
                }
            }
        })
        .detach();
    }
}

/// Uses half of the cores, so that searches and other programs keep theirs.
fn read_folders(roots: &[PathBuf], skip: &[&str]) -> Index {
    let cores = std::thread::available_parallelism().map_or(2, usize::from);
    match rayon::ThreadPoolBuilder::new()
        .num_threads(cores.div_ceil(2))
        .build()
    {
        Ok(pool) => pool.install(|| scan(roots, skip)),
        Err(_) => scan(roots, skip),
    }
}
