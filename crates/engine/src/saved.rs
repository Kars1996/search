//! Keeps an index in a file, so that a start doesn't have to read the drives again.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;

use rayon::prelude::*;

use crate::fold::fold_copy;
use crate::index::{Id, Index, NO_PARENT, Root};
use crate::journal::Position;
use crate::kind::Kind;
use crate::rules::{Place, Rule, Rules};

/// The last number goes up when the layout of the file changes.
const MAGIC: u64 = u64::from_le_bytes(*b"MARKER\0\x02");

const NAMES_PER_TASK: usize = 64 * 1024;

fn broken() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "the saved list is damaged")
}

/// Sums up bytes, to notice a file that was cut off or damaged.
#[derive(Default)]
struct Checksum(u64);

impl Checksum {
    fn add(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for word in words {
            self.add_word(u64::from_le_bytes(*word));
        }
        for byte in rest {
            self.add_word(u64::from(*byte));
        }
    }

    fn add_word(&mut self, word: u64) {
        self.0 = (self.0 ^ word)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .rotate_left(29);
    }
}

struct Writer<W> {
    to: W,
    sum: Checksum,
}

impl<W: Write> Writer<W> {
    fn number(&mut self, number: u64) -> io::Result<()> {
        self.raw(&number.to_le_bytes())
    }

    /// Writes how many bytes there are and then the bytes.
    fn bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.number(bytes.len() as u64)?;
        self.raw(bytes)
    }

    fn numbers<T: Copy, const N: usize>(
        &mut self,
        numbers: &[T],
        to_bytes: fn(T) -> [u8; N],
    ) -> io::Result<()> {
        let bytes: Vec<u8> = numbers
            .iter()
            .flat_map(|number| to_bytes(*number))
            .collect();
        self.bytes(&bytes)
    }

    fn raw(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.sum.add(bytes);
        self.to.write_all(bytes)
    }
}

struct Reader<R> {
    from: R,
    sum: Checksum,
    /// The bytes that are left in the file, which no length in it can be larger than.
    left: u64,
}

impl<R: Read> Reader<R> {
    fn number(&mut self) -> io::Result<u64> {
        let mut bytes = [0; 8];
        self.raw(&mut bytes)?;
        Ok(u64::from_le_bytes(bytes))
    }

    fn bytes(&mut self) -> io::Result<Vec<u8>> {
        let length = self.number()?;
        if length > self.left {
            return Err(broken());
        }
        let mut bytes = vec![0; length as usize];
        self.raw(&mut bytes)?;
        Ok(bytes)
    }

    fn numbers<T, const N: usize>(&mut self, from_bytes: fn([u8; N]) -> T) -> io::Result<Vec<T>> {
        let bytes = self.bytes()?;
        let (numbers, rest) = bytes.as_chunks::<N>();
        if !rest.is_empty() {
            return Err(broken());
        }
        Ok(numbers.iter().map(|number| from_bytes(*number)).collect())
    }

    fn raw(&mut self, bytes: &mut [u8]) -> io::Result<()> {
        self.left = self
            .left
            .checked_sub(bytes.len() as u64)
            .ok_or_else(broken)?;
        self.from.read_exact(bytes)?;
        self.sum.add(bytes);
        Ok(())
    }
}

impl Index {
    /// Writes a new file and then puts it in the place of the old one, so a crash can't leave half.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let unfinished = path.with_extension("new");
        let mut file = Writer {
            to: BufWriter::new(File::create(&unfinished)?),
            sum: Checksum::default(),
        };
        self.write(&mut file)?;
        let sum = file.sum.0;
        file.number(sum)?;
        file.to.into_inner()?.sync_all()?;
        fs::rename(unfinished, path)
    }

    fn write(&self, file: &mut Writer<impl Write>) -> io::Result<()> {
        file.number(MAGIC)?;
        file.number(self.rules.list().len() as u64)?;
        for rule in self.rules.list() {
            file.bytes(rule.folder.as_bytes())?;
            file.number(rule.place as u64)?;
        }
        file.number(self.roots.len() as u64)?;
        for root in &self.roots {
            let position = root.position.unwrap_or(Position {
                journal: 0,
                next: -1,
            });
            file.number(position.journal)?;
            file.number(position.next as u64)?;
            let (numbers, ids): (Vec<u64>, Vec<Id>) = root.folders.iter().unzip();
            file.numbers(&numbers, u64::to_le_bytes)?;
            file.numbers(&ids, u32::to_le_bytes)?;
        }
        file.bytes(&self.names)?;
        file.numbers(&self.starts, u32::to_le_bytes)?;
        file.numbers(&self.parents, u32::to_le_bytes)?;
        file.numbers(&self.sizes, u64::to_le_bytes)?;
        file.numbers(&self.modified, u32::to_le_bytes)?;
        file.numbers(&self.kinds, |kind| [kind as u8])?;
        file.numbers(&self.hidden, |is_hidden| [is_hidden.into()])?;
        file.numbers(&self.background, |is_background| [is_background.into()])?;
        file.numbers(&self.gone, |is_gone| [is_gone.into()])
    }

    pub fn load(path: &Path) -> io::Result<Index> {
        let file = File::open(path)?;
        let mut file = Reader {
            left: file.metadata()?.len(),
            from: BufReader::new(file),
            sum: Checksum::default(),
        };
        let mut index = Index::read(&mut file)?;
        let sum = file.sum.0;
        if file.number()? != sum || !index.fits_together() {
            return Err(broken());
        }
        index.folded = index.fold_names();
        if index.gone.contains(&true) {
            index = index.without_gone();
        }
        Ok(index)
    }

    fn read(file: &mut Reader<impl Read>) -> io::Result<Index> {
        if file.number()? != MAGIC {
            return Err(broken());
        }
        let mut rules = Vec::new();
        for _ in 0..file.number()? {
            let folder = String::from_utf8(file.bytes()?).map_err(|_| broken())?;
            let place = Place::from_number(file.number()? as u8).ok_or_else(broken)?;
            rules.push(Rule { folder, place });
        }
        let mut roots = Vec::new();
        for _ in 0..file.number()? {
            let (journal, next) = (file.number()?, file.number()? as i64);
            let position = (next >= 0).then_some(Position { journal, next });
            let numbers = file.numbers(u64::from_le_bytes)?;
            let ids = file.numbers(u32::from_le_bytes)?;
            roots.push(Root {
                folders: numbers.into_iter().zip(ids).collect(),
                position,
            });
        }
        Ok(Index {
            names: file.bytes()?,
            folded: Vec::new(),
            starts: file.numbers(u32::from_le_bytes)?,
            parents: file.numbers(u32::from_le_bytes)?,
            sizes: file.numbers(u64::from_le_bytes)?,
            modified: file.numbers(u32::from_le_bytes)?,
            kinds: file
                .bytes()?
                .into_iter()
                .map(|number| Kind::from_number(number).ok_or_else(broken))
                .collect::<io::Result<_>>()?,
            hidden: file.numbers(|[number]| number != 0)?,
            background: file.numbers(|[number]| number != 0)?,
            gone: file.numbers(|[number]| number != 0)?,
            roots,
            rules: Rules::new(&rules),
        })
    }

    /// Whether every id and offset points at something, so that no search can go wrong later.
    fn fits_together(&self) -> bool {
        let count = self.parents.len();
        let lengths = [
            self.starts.len().saturating_sub(1),
            self.sizes.len(),
            self.modified.len(),
            self.kinds.len(),
            self.hidden.len(),
            self.background.len(),
            self.gone.len(),
        ];
        lengths.iter().all(|length| *length == count)
            && self.starts.first() == Some(&0)
            && self.starts.last().map(|end| *end as usize) == Some(self.names.len())
            && self.starts.is_sorted_by(|a, b| a < b)
            && self.roots.len() <= count
            && (0..).zip(&self.parents).all(|(id, parent): (Id, _)| {
                if (id as usize) < self.roots.len() {
                    *parent == NO_PARENT
                } else {
                    *parent < id
                }
            })
            && self
                .roots
                .iter()
                .all(|root| root.folders.iter().all(|(_, id)| (id as usize) < count))
    }

    fn fold_names(&self) -> Vec<u8> {
        let mut folded = self.names.clone();
        let mut rest = folded.as_mut_slice();
        let mut tasks = Vec::new();
        for first in (0..self.len()).step_by(NAMES_PER_TASK) {
            let last = (first + NAMES_PER_TASK).min(self.len());
            let bytes = self.starts[last] - self.starts[first];
            let (part, after) = rest.split_at_mut(bytes as usize);
            tasks.push((&self.starts[first..=last], part));
            rest = after;
        }
        tasks.into_par_iter().for_each(|(starts, part)| {
            for name in starts.windows(2) {
                let (from, to) = (name[0] as usize, name[1] as usize);
                let start = starts[0] as usize;
                fold_copy(&self.names[from..to], &mut part[from - start..to - start]);
            }
        });
        folded
    }

    /// The same files without the places of removed ones.
    fn without_gone(self) -> Index {
        let mut new_ids = Vec::with_capacity(self.len());
        let mut index = Index::new(Vec::new(), Rules::new(self.rules.list()));
        for id in 0..self.len() {
            new_ids.push(index.len() as Id);
            if self.gone[id] {
                continue;
            }
            let bytes = self.starts[id] as usize..self.starts[id + 1] as usize;
            index.names.extend_from_slice(&self.names[bytes.clone()]);
            index.folded.extend_from_slice(&self.folded[bytes]);
            index.starts.push(index.names.len() as u32);
            let parent = self.parents[id];
            index.parents.push(match parent {
                NO_PARENT => NO_PARENT,
                // It is above this one, so it has its new id already.
                parent => new_ids[parent as usize],
            });
            index.sizes.push(self.sizes[id]);
            index.modified.push(self.modified[id]);
            index.kinds.push(self.kinds[id]);
            index.hidden.push(self.hidden[id]);
            index.background.push(self.background[id]);
            index.gone.push(false);
        }
        index.roots = self.roots;
        for root in &mut index.roots {
            let kept = root
                .folders
                .iter()
                .filter(|(_, id)| !self.gone[*id as usize]);
            root.folders = kept
                .map(|(number, id)| (number, new_ids[id as usize]))
                .collect();
        }
        index
    }
}
