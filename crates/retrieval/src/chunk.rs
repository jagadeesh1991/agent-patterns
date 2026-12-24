//! Cuts code into the pieces that are searched.

use crate::{corpus::File, parse::Item};

/// Longest chunk made by [`by_item`]. Few functions are longer.
const LINES: usize = 40;
/// Size of the chunks made by [`fixed`]. The best of 10, 20 and 40 on the development questions.
const FIXED_LINES: usize = 20;
const FIXED_OVERLAP: usize = 5;

#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    pub file: usize,
    pub start: usize,
    pub end: usize,
    /// Where the code is from. Empty unless added by [`with_context`].
    pub context: String,
    /// Index of the item, for chunks made by [`by_item`].
    pub item: Option<usize>,
}

impl Chunk {
    /// The text that is indexed.
    pub fn text(&self, files: &[File]) -> String {
        let file = &files[self.file];
        let lines = (self.start..=self.end).filter_map(|line| file.visible(line));
        let context = (!self.context.is_empty()).then_some(self.context.as_str());
        context
            .into_iter()
            .chain(lines)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Windows of a fixed number of lines that overlap, wherever functions begin or end.
pub fn fixed(files: &[File]) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    for (file, source) in files.iter().enumerate() {
        // Count visible lines, so that hidden comments don't make some chunks nearly empty.
        let lines: Vec<usize> = (0..source.lines.len())
            .filter(|&line| source.visible(line).is_some())
            .collect();
        for start in (0..lines.len()).step_by(FIXED_LINES - FIXED_OVERLAP) {
            let end = (start + FIXED_LINES).min(lines.len()) - 1;
            chunks.push(Chunk {
                file,
                start: lines[start],
                end: lines[end],
                context: String::new(),
                item: None,
            });
            if end + 1 == lines.len() {
                break;
            }
        }
    }
    chunks
}

/// One chunk for each function, type and constant. Long ones are split.
pub fn by_item(items: &[Item]) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    for (index, item) in items.iter().enumerate() {
        for start in (item.start..=item.end).step_by(LINES) {
            chunks.push(Chunk {
                file: item.file,
                start,
                end: (start + LINES - 1).min(item.end),
                context: String::new(),
                item: Some(index),
            });
        }
    }
    chunks
}

/// Adds the file and the type to each chunk, such as `ignore walk WalkBuilder::hidden`.
pub fn with_context(mut chunks: Vec<Chunk>, files: &[File], items: &[Item]) -> Vec<Chunk> {
    for chunk in &mut chunks {
        if let Some(item) = chunk.item {
            let path = files[chunk.file].path.replace("/src/", " ");
            let path = path.trim_end_matches(".rs").replace('/', " ");
            chunk.context = format!("// {path} {}", items[item].qualified());
        }
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_chunks_cover_every_visible_line() {
        let line = |i: usize| {
            if i.is_multiple_of(3) {
                "/// doc"
            } else {
                "code"
            }
        };
        let files = [File {
            path: "a.rs".into(),
            lines: (0..200).map(|i| line(i).to_owned()).collect(),
        }];
        let chunks = fixed(&files);
        for i in (0..200).filter(|i| files[0].visible(*i).is_some()) {
            assert!(chunks.iter().any(|c| (c.start..=c.end).contains(&i)));
        }
        for chunk in &chunks {
            assert!(chunk.text(&files).lines().count() <= FIXED_LINES);
        }
    }
}
