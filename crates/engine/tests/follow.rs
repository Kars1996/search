use std::fs;
use std::path::PathBuf;
use std::process::Command;

use marker_engine::{Index, Place, Query, Rule, Sort, scan};
use tempfile::TempDir;

fn rules() -> Vec<Rule> {
    vec![Rule::new("node_modules", Place::Skip)]
}

struct Followed {
    folder: TempDir,
    index: Index,
}

impl Followed {
    fn new(files: &[&str]) -> Followed {
        let folder = tempfile::tempdir().unwrap();
        for name in files {
            write(&folder, name, "");
        }
        let index = scan(&[folder.path().to_path_buf()], &rules());
        Followed { folder, index }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// Catches up, and returns the path of every file.
    fn files(&mut self) -> Vec<String> {
        let changes = self.index.changes();
        self.index.apply(changes);
        paths(&self.index, &self.folder)
    }
}

fn write(folder: &TempDir, name: &str, text: &str) {
    let path = folder.path().join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn paths(index: &Index, folder: &TempDir) -> Vec<String> {
    let mut paths: Vec<String> = index
        .search(&Query::default())
        .into_iter()
        .map(|id| {
            let path = index.path(id);
            let inside = path.strip_prefix(folder.path()).unwrap();
            inside.display().to_string()
        })
        .collect();
    paths.sort();
    paths
}

#[test]
fn follows_new_and_deleted_files() {
    let mut followed = Followed::new(&["a.txt", r"one\b.txt"]);
    write(&followed.folder, r"one\new.txt", "");
    write(&followed.folder, r"two\deep\c.txt", "");
    write(&followed.folder, r"two\node_modules\skipped.txt", "");
    fs::remove_file(followed.path("a.txt")).unwrap();
    let files = [r"one\b.txt", r"one\new.txt", r"two\deep\c.txt"];
    assert_eq!(followed.files(), files);
    // It also follows the folders that it found this way.
    write(&followed.folder, r"two\deep\d.txt", "");
    fs::remove_dir_all(followed.path("one")).unwrap();
    let files = [r"two\deep\c.txt", r"two\deep\d.txt"];
    assert_eq!(followed.files(), files);
}

#[test]
fn follows_folders_that_move() {
    let mut followed = Followed::new(&[r"one\deep\a.txt", r"two\b.txt"]);
    fs::rename(followed.path("one"), followed.path(r"two\moved")).unwrap();
    let files = [r"two\b.txt", r"two\moved\deep\a.txt"];
    assert_eq!(followed.files(), files);
    write(&followed.folder, r"two\moved\deep\c.txt", "");
    fs::rename(followed.path("two"), followed.path("one")).unwrap();
    let files = [
        r"one\b.txt",
        r"one\moved\deep\a.txt",
        r"one\moved\deep\c.txt",
    ];
    assert_eq!(followed.files(), files);
}

#[test]
fn notices_a_folder_that_was_replaced() {
    let mut followed = Followed::new(&[r"one\a.txt", "thing"]);
    fs::remove_dir_all(followed.path("one")).unwrap();
    write(&followed.folder, r"one\b.txt", "");
    fs::remove_file(followed.path("thing")).unwrap();
    write(&followed.folder, r"thing\c.txt", "");
    assert_eq!(followed.files(), [r"one\b.txt", r"thing\c.txt"]);
}

#[test]
fn follows_the_size_of_a_file() {
    let mut followed = Followed::new(&["a.txt", "b.txt"]);
    write(&followed.folder, "b.txt", "longer");
    followed.files();
    let largest = Query {
        sort: Sort::Largest,
        ..Query::default()
    };
    let found = followed.index.search(&largest);
    assert_eq!(followed.index.name(found[0]), "b.txt");
    assert_eq!(followed.index.size(found[0]), 6);
}

#[test]
fn notices_what_windows_hides() {
    let mut followed = Followed::new(&[r"one\file.a", r"two\file.b"]);
    let set = |name: &str, flag: &str| {
        let mut attrib = Command::new("attrib");
        let worked = attrib.arg(flag).arg(followed.folder.path().join(name));
        assert!(worked.status().unwrap().success());
    };
    set("two", "+h");
    followed.index.apply(followed.index.changes());
    assert_eq!(order(&followed.index), ["file.a", "file.b"]);
    set("two", "-h");
    set("one", "+h");
    followed.index.apply(followed.index.changes());
    assert_eq!(order(&followed.index), ["file.b", "file.a"]);
}

#[test]
fn a_saved_index_goes_on_where_it_stopped() {
    let mut followed = Followed::new(&[r"one\É.txt", r"two\b.txt", "c.txt"]);
    fs::remove_dir_all(followed.path("two")).unwrap();
    followed.files();
    let place = tempfile::tempdir().unwrap();
    let saved = place.path().join("files.index");
    followed.index.save(&saved).unwrap();

    write(&followed.folder, r"one\new.txt", "");
    followed.index = Index::load(&saved).unwrap();
    assert!(
        followed
            .index
            .is_of(&[followed.folder.path().to_path_buf()], &rules())
    );
    assert!(!followed.index.is_of(&[], &rules()));
    assert_eq!(
        paths(&followed.index, &followed.folder),
        ["c.txt", r"one\É.txt"]
    );
    let accent = Query {
        text: "é".into(),
        ..Query::default()
    };
    assert_eq!(followed.index.search(&accent).len(), 1);
    let files = ["c.txt", r"one\new.txt", r"one\É.txt"];
    assert_eq!(followed.files(), files);
}

fn order(index: &Index) -> Vec<String> {
    let found = index.search(&Query {
        text: "file".into(),
        ..Query::default()
    });
    found.into_iter().map(|id| index.name(id)).collect()
}

#[test]
fn goes_over_to_other_rules() {
    let mut followed = Followed::new(&[
        r"build\file.a",
        r"build\keep\file.b",
        r"node_modules\file.c",
        r"src\file.d",
    ]);
    let root = [followed.folder.path().to_path_buf()];
    assert_eq!(order(&followed.index).len(), 3);

    let keep = followed.path(r"build\keep").display().to_string();
    let mut changed = rules();
    changed.push(Rule::new("Build", Place::Last));
    changed.push(Rule::new(keep, Place::Show));
    assert!(followed.index.set_rules(&changed));
    assert!(followed.index.is_of(&root, &changed));
    assert_eq!(order(&followed.index)[2], "file.a");
    assert_eq!(order(&scan(&root, &changed))[2], "file.a");

    changed[1].place = Place::Skip;
    assert!(followed.index.set_rules(&changed));
    assert_eq!(order(&followed.index), ["file.d"]);
    write(&followed.folder, r"build\file.new", "");
    assert_eq!(followed.files(), [r"src\file.d"]);

    // Nothing in there was kept, so it has to be read again.
    assert!(!followed.index.set_rules(&rules()));
    assert!(followed.index.is_of(&root, &changed));
}

#[test]
fn refuses_a_damaged_file() {
    let followed = Followed::new(&["a.txt", r"one\b.txt"]);
    let place = tempfile::tempdir().unwrap();
    let saved = place.path().join("files.index");
    followed.index.save(&saved).unwrap();
    let whole = fs::read(&saved).unwrap();
    for at in 0..whole.len() {
        let mut bytes = whole.clone();
        bytes[at] ^= 0x41;
        fs::write(&saved, bytes).unwrap();
        assert!(Index::load(&saved).is_err(), "byte {at}");
    }
    fs::write(&saved, &whole[..whole.len() / 2]).unwrap();
    assert!(Index::load(&saved).is_err());
}
