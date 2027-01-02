//! Times a scan and a few searches on this computer:
//! `cargo run --release -p marker-engine --example measure -- C:\`

use std::hint::black_box;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use marker_engine::{Query, Sort, scan};

const ROUNDS: u32 = 20;

fn main() {
    let roots: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let start = Instant::now();
    let index = scan(&roots, &["node_modules", ".git"]);
    println!("{} names in {:?}", index.len(), start.elapsed());

    for (text, sort) in [
        ("", Sort::Best),
        ("e", Sort::Best),
        ("e", Sort::Name),
        ("main", Sort::Best),
        ("src main", Sort::Best),
        ("quarterly budget", Sort::Best),
    ] {
        let query = Query {
            text: text.into(),
            sort,
            ..Query::default()
        };
        let mut times: Vec<Duration> = (0..ROUNDS)
            .map(|_| {
                let start = Instant::now();
                black_box(index.search(&query));
                start.elapsed()
            })
            .collect();
        times.sort();
        let (middle, slowest) = (times[times.len() / 2], times[times.len() - 1]);
        let files = index.search(&query).len();
        println!("{text:?} by {sort:?}: {files} files, {middle:?}, slowest {slowest:?}");
    }
}
