//! The indexed code of one directory, and the two questions it can answer.

use std::{
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use anyhow::{Result, ensure};
use code_index::{
    File,
    calls::{self, Fit},
    chunk::{self, Chunk},
    keyword::{Index, Terms},
    parse::{self, Item},
};

/// Longest answer in bytes: about 2,000 tokens. The same as in the comparison of search systems.
pub const BUDGET: usize = 8_000;
/// Larger files are usually generated.
const MAX_FILE: u64 = 1_000_000;

/// Changes when a file is added, removed or edited.
type Stamp = Vec<(PathBuf, u64, Option<SystemTime>)>;

pub struct Code {
    root: PathBuf,
    stamp: Stamp,
    files: Vec<File>,
    items: Vec<Item>,
    chunks: Vec<Chunk>,
    index: Index,
}

impl Code {
    pub fn open(root: &Path) -> Result<Self> {
        let root = root.canonicalize()?;
        ensure!(root.is_dir(), "{} is not a directory", root.display());
        let stamp = stamp(&root);
        Self::build(root, stamp)
    }

    fn build(root: PathBuf, stamp: Stamp) -> Result<Self> {
        let mut files = Vec::new();
        for (path, _, _) in &stamp {
            // A file can disappear or not be UTF-8. The others are still worth searching.
            if let Ok(text) = fs::read_to_string(path) {
                let name = path.strip_prefix(&root)?.to_string_lossy();
                files.push(File::new(name, &text));
            }
        }
        let items = parse::items(&files)?;
        let chunks = chunk::by_item(&items);
        let texts: Vec<String> = chunks.iter().map(|c| indexed(c, &files, &items)).collect();
        let index = Index::new(&texts, Terms::SplitIdentifiers);
        Ok(Self {
            root,
            stamp,
            files,
            items,
            chunks,
            index,
        })
    }

    /// Reads the code again if a file changed, because an agent edits while it searches.
    pub fn refresh(&mut self) -> Result<()> {
        let stamp = stamp(&self.root);
        if stamp != self.stamp {
            *self = Self::build(self.root.clone(), stamp)?;
        }
        Ok(())
    }

    pub fn summary(&self) -> String {
        format!("{} files, {} items", self.files.len(), self.items.len())
    }

    /// The best pieces of code for a query, as many as fit.
    pub fn search(&self, query: &str) -> String {
        let ranked = self.index.search(query);
        if ranked.is_empty() {
            return "Nothing found. The search matches words and parts of names, so try other words.".into();
        }
        let mut answer = String::new();
        let mut shown = 0;
        for &index in &ranked {
            let chunk = &self.chunks[index];
            let lines = &self.files[chunk.file].lines[chunk.start..=chunk.end];
            let item = &self.items[chunk.item.expect("made by item")];
            let place = self.place(chunk.file, chunk.start, chunk.end, item);
            let block = format!("{place}\n{}\n\n", lines.join("\n"));
            if answer.len() + block.len() > BUDGET {
                break;
            }
            answer += &block;
            shown += 1;
        }
        if shown == 0 {
            // One very long line. Say where it is instead of cutting it.
            let chunk = &self.chunks[ranked[0]];
            let item = &self.items[chunk.item.expect("made by item")];
            return format!(
                "The best result is too long to show: {}",
                self.place(chunk.file, chunk.start, chunk.end, item)
            );
        }
        let _ = write!(answer, "{shown} of {} results shown.", ranked.len());
        answer
    }

    /// The functions that call `name`, which may be written as `Type::name`.
    pub fn callers(&self, name: &str) -> String {
        let name = name.trim().trim_end_matches("()");
        let (owner, short) = calls::split(name);
        let is_defined = |item: &Item| {
            item.is_fn && item.name == short && (owner.is_none() || item.owner.as_deref() == owner)
        };
        let mut found = calls::lookup(&self.items, owner, short);
        // A function that calls its own name says nothing about what a change would affect.
        found.retain(|&(_, index)| !is_defined(&self.items[index]));
        found.sort();
        let defined = self.items.iter().filter(|item| is_defined(item));
        let mut answer = String::new();
        for item in defined {
            let place = self.place(item.file, item.start, item.end, item);
            let _ = writeln!(answer, "Defined: {place}");
        }
        if answer.is_empty() {
            let _ = writeln!(answer, "No function `{name}` is defined in this directory.");
        }
        let titles = [
            (Fit::Named, "Callers"),
            (
                Fit::Method,
                "Possible callers: `x.name()` where the type of `x` is not known here. Check them",
            ),
        ];
        for (fit, title) in titles {
            let group: Vec<usize> = found.iter().filter(|c| c.0 == fit).map(|c| c.1).collect();
            if group.is_empty() {
                continue;
            }
            let _ = writeln!(answer, "\n{title} ({}):", group.len());
            for (shown, &index) in group.iter().enumerate() {
                let item = &self.items[index];
                let line = self.place(item.file, item.start, item.end, item);
                if answer.len() + line.len() > BUDGET {
                    let _ = writeln!(answer, "and {} more", group.len() - shown);
                    break;
                }
                let _ = writeln!(answer, "{line}");
            }
        }
        let others = found.iter().filter(|c| c.0 == Fit::Other).count();
        if others > 0 {
            let _ = writeln!(
                answer,
                "\nLeft out, because they call another `{short}`: {others}."
            );
        }
        if found.is_empty() {
            answer += "\nNo calls found.";
        }
        answer += "\nNot seen: calls inside macros, functions passed as values, and test code.";
        answer
    }

    /// For example `src/walk.rs:12-40 WalkBuilder::new`.
    fn place(&self, file: usize, start: usize, end: usize, item: &Item) -> String {
        let path = &self.files[file].path;
        format!("{path}:{}-{} {}", start + 1, end + 1, item.qualified())
    }
}

/// The path, the name, the documentation and the code.
fn indexed(chunk: &Chunk, files: &[File], items: &[Item]) -> String {
    let item = &items[chunk.item.expect("made by item")];
    let mut text = format!("{} {}\n", files[chunk.file].path, item.qualified());
    if chunk.start == item.start {
        text += &item.doc(files).join("\n");
        text += "\n";
    }
    text + &files[chunk.file].lines[chunk.start..=chunk.end].join("\n")
}

/// Rust files that Git would not ignore. Links are not followed, so nothing outside is read.
fn stamp(root: &Path) -> Stamp {
    let walk = ignore::WalkBuilder::new(root).require_git(false).build();
    let mut stamp: Stamp = walk
        .flatten()
        .filter(|entry| entry.file_type().is_some_and(|t| t.is_file()))
        .filter(|entry| entry.path().extension().is_some_and(|e| e == "rs"))
        .filter_map(|entry| {
            let data = entry.metadata().ok()?;
            Some((entry.into_path(), data.len(), data.modified().ok()))
        })
        .filter(|(_, size, _)| *size <= MAX_FILE)
        .collect();
    stamp.sort();
    stamp
}
