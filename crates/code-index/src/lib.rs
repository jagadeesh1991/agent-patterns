//! Finds functions, types and calls in Rust code, and searches them by keyword. Needs no model.

pub mod calls;
pub mod chunk;
pub mod keyword;
pub mod parse;

/// A source file. Lines are numbered from 0.
pub struct File {
    pub path: String,
    pub lines: Vec<String>,
}

impl File {
    pub fn new(path: impl Into<String>, text: &str) -> Self {
        let lines = text.lines().map(str::to_owned).collect();
        Self {
            path: path.into(),
            lines,
        }
    }

    /// The line as the compared search systems see it, or `None` if it is hidden or blank.
    ///
    /// Doc comments are hidden, because the questions of the comparison are made from them.
    pub fn visible(&self, line: usize) -> Option<&str> {
        let text = self.lines[line].as_str();
        let start = text.trim_start();
        let is_doc = start.starts_with("///") || start.starts_with("//!");
        (!start.is_empty() && !is_doc).then_some(text)
    }
}
