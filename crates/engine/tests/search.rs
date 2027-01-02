use std::fs::{self, File};
use std::os::windows::fs::symlink_dir;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use marker_engine::{Id, Index, Kind, Place, Query, Rule, Sort, highlights, scan};
use tempfile::TempDir;

/// Makes each file as many bytes long as its place in the list, and each newer than the last.
fn folder_with(files: &[&str]) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (place, name) in files.iter().enumerate() {
        let path = folder.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![0; place]).unwrap();
        let changed = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + place as u64);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(changed)
            .unwrap();
    }
    folder
}

fn rules() -> Vec<Rule> {
    vec![
        Rule::new("node_modules", Place::Skip),
        Rule::new("AppData", Place::Last),
    ]
}

fn read(folder: &TempDir) -> Index {
    scan(&[folder.path().to_path_buf()], &rules())
}

fn names(index: &Index, ids: Vec<Id>) -> Vec<String> {
    ids.into_iter().map(|id| index.name(id)).collect()
}

fn search(files: &[&str], query: Query) -> Vec<String> {
    let index = read(&folder_with(files));
    names(&index, index.search(&query))
}

fn text(text: &str) -> Query {
    Query {
        text: text.into(),
        ..Query::default()
    }
}

#[test]
fn reads_the_path_size_and_date_of_each_file() {
    let folder = folder_with(&["a.txt", r"one\two\b.PNG"]);
    let index = read(&folder);
    let found = index.search(&text("b.png"));
    assert_eq!(found.len(), 1);
    assert_eq!(index.path(found[0]), folder.path().join(r"one\two\b.PNG"));
    assert_eq!(index.size(found[0]), 1);
    assert_eq!(index.modified(found[0]), 1_000_001);
    assert_eq!(index.kind(found[0]), Kind::Picture);
}

#[test]
fn reads_names_that_are_long_or_not_english() {
    let deep = format!(r"{0}\{0}\{0}\日本.txt", "x".repeat(120));
    let folder = tempfile::tempdir().unwrap();
    let long = PathBuf::from(format!(r"\\?\{}\{deep}", folder.path().display()));
    fs::create_dir_all(long.parent().unwrap()).unwrap();
    fs::write(&long, "").unwrap();
    let index = read(&folder);
    assert_eq!(names(&index, index.search(&text("日本"))), ["日本.txt"]);
}

#[test]
fn leaves_out_skipped_folders() {
    let files = [
        "keep.js",
        r"node_modules\drop.js",
        r"src\Node_Modules\drop.js",
    ];
    assert_eq!(search(&files, text("js")), ["keep.js"]);
}

#[test]
fn does_not_follow_links() {
    let folder = folder_with(&[r"real\a.txt"]);
    // Windows only lets some accounts make links, so there may be nothing to check.
    if symlink_dir(folder.path(), folder.path().join("loop")).is_err() {
        return;
    }
    assert_eq!(read(&folder).search(&text("a.txt")).len(), 1);
}

#[test]
fn a_folder_that_does_not_exist_has_no_files() {
    let index = scan(&[Path::new(r"C:\no such folder here").into()], &[]);
    assert!(index.search(&Query::default()).is_empty());
}

#[test]
fn ignores_capitals() {
    assert_eq!(
        search(&["README.md", "ÉTÉ.md"], text("readme")),
        ["README.md"]
    );
    assert_eq!(search(&["README.md", "ÉTÉ.md"], text("été")), ["ÉTÉ.md"]);
}

#[test]
fn every_word_is_in_the_path_and_one_is_in_the_name() {
    let files = [
        r"marker\src\main.rs",
        r"kensa\src\main.rs",
        r"marker\notes.txt",
    ];
    assert_eq!(search(&files, text("main marker")), ["main.rs"]);
    assert_eq!(search(&files, text(r"marker\src\main")), ["main.rs"]);
    assert!(search(&files, text("marker kensa")).is_empty());
    assert!(search(&files, text("src")).is_empty());
}

#[test]
fn a_word_does_not_match_across_two_names() {
    assert!(search(&["ab", "cd"], text("bc")).is_empty());
}

#[test]
fn the_best_match_comes_first() {
    let files = [
        "domain.rs",
        "my-main.rs",
        "mainly.rs",
        "main.rs",
        r".cache\main.rs",
    ];
    let folder = folder_with(&files);
    let index = read(&folder);
    let paths: Vec<PathBuf> = index
        .search(&text("main"))
        .into_iter()
        .map(|id| index.path(id).strip_prefix(folder.path()).unwrap().into())
        .collect();
    let expected = [
        "main.rs",
        "mainly.rs",
        "my-main.rs",
        "domain.rs",
        r".cache\main.rs",
    ];
    assert_eq!(paths, expected.map(PathBuf::from));
}

#[test]
fn the_order_of_the_words_does_not_matter() {
    let files = [r"src\main.rs", r"src\domain.rs"];
    for words in ["src main", "main src"] {
        assert_eq!(search(&files, text(words)), ["main.rs", "domain.rs"]);
    }
}

#[test]
fn files_of_apps_come_after_yours() {
    let files = ["old main.rs", r"AppData\Local\main.rs"];
    assert_eq!(search(&files, text("main")), ["old main.rs", "main.rs"]);
}

#[test]
fn sorts_by_date_name_and_size() {
    let sorted = |sort| {
        let query = Query {
            sort,
            ..Query::default()
        };
        search(&["a", "c", "B"], query)
    };
    assert_eq!(sorted(Sort::Newest), ["B", "c", "a"]);
    assert_eq!(sorted(Sort::Name), ["a", "B", "c"]);
    assert_eq!(sorted(Sort::Largest), ["B", "c", "a"]);
}

#[test]
fn filters_by_kind_and_folder() {
    let folder = folder_with(&[r"in\deep\a.png", r"in\a.txt", r"out\a.png"]);
    let index = read(&folder);
    let pictures = Query {
        kind: Some(Kind::Picture),
        ..text("a")
    };
    assert_eq!(names(&index, index.search(&pictures)), ["a.png", "a.png"]);

    let document = index.search(&text("a.txt"))[0];
    let inside = Query {
        folder: index.parent(document),
        ..pictures
    };
    let found = index.search(&inside);
    assert_eq!(found.len(), 1);
    assert_eq!(index.path(found[0]), folder.path().join(r"in\deep\a.png"));
}

#[test]
fn finds_the_same_files_when_the_work_is_split() {
    // More names than one task takes, so matches fall in different tasks.
    let folder = tempfile::tempdir().unwrap();
    for part in 0..35 {
        let inside = folder.path().join(format!("part {part}"));
        fs::create_dir(&inside).unwrap();
        for file in 0..1000 {
            File::create(inside.join(format!("{}.txt", part * 1000 + file))).unwrap();
        }
    }
    let index = read(&folder);
    assert_eq!(index.search(&Query::default()).len(), 35_000);
    let found = index.search(&text("77"));
    let expected = (0..35_000).filter(|number: &i32| number.to_string().contains("77"));
    assert_eq!(found.len(), expected.count());
}

#[test]
fn marks_the_words_in_a_name() {
    assert_eq!(highlights("Main-Menu.rs", "menu main"), [0..4, 5..9]);
    assert_eq!(highlights("banana-main", "ana nan main"), [1..5, 7..11]);
    assert!(highlights("banana", "src").is_empty());
    assert!(highlights("banana", "").is_empty());
}

#[test]
fn finds_folders_only_when_asked() {
    let files = [r"main\main.rs", r"old main\b.rs"];
    assert_eq!(search(&files, text("main")), ["main.rs"]);
    let folders = Query {
        kind: Some(Kind::Folder),
        ..text("main")
    };
    assert_eq!(search(&files, folders), ["main", "old main"]);
}

#[test]
fn keeps_new_and_large_files() {
    let files = ["0.txt", "1.txt", "2.txt", "3.txt"];
    let new = Query {
        since: Some(1_000_002),
        sort: Sort::Name,
        ..Query::default()
    };
    assert_eq!(search(&files, new), ["2.txt", "3.txt"]);
    let large = Query {
        at_least: 3,
        ..Query::default()
    };
    assert_eq!(search(&files, large), ["3.txt"]);
}

#[test]
fn finds_a_folder_by_its_path() {
    let folder = folder_with(&[r"one\src\a.rs", r"two\src\b.rs"]);
    let index = read(&folder);
    let wanted = folder.path().join(r"TWO\Src");
    let id = index.folder(&wanted).unwrap();
    let inside = Query {
        folder: Some(id),
        ..Query::default()
    };
    assert_eq!(names(&index, index.search(&inside)), ["b.rs"]);
    // Windows writes a drive as `C:\`, with a backslash at the end.
    for top in [folder.path().into(), folder.path().join("")] {
        let id = index.folder(&top).unwrap();
        assert_eq!(index.parent(id), None);
    }
    assert_eq!(index.folder(&folder.path().join("three")), None);
}
