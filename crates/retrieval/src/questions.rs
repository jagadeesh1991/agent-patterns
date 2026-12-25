//! Makes the questions and their answers from the code itself, so that nobody's opinion is in them.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    process::Command,
};

use anyhow::{Context, Result};
use protobuf::Message;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use code_index::{File, parse::Item};

use crate::corpus::{self, VENDOR};

pub const QUESTIONS: &str = "crates/retrieval/questions.json";

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// The first sentence of a function's documentation. The answer is that function.
    Meaning,
    /// "Where is `x` defined?"
    Name,
    /// "Which functions use `x`?" The answers come from rust-analyzer.
    Usage,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Split {
    /// For developing and tuning.
    Dev,
    /// For the published result only.
    Test,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Question {
    pub id: String,
    pub kind: Kind,
    pub split: Split,
    pub text: String,
    pub answers: Vec<Span>,
}

/// Lines of a file, counted from 0, both ends included.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Span {
    pub path: String,
    pub start: usize,
    pub end: usize,
}

const DEV: usize = 100;
const TEST: usize = 200;

pub fn load() -> Result<Vec<Question>> {
    let text = fs::read_to_string(QUESTIONS).context("run `retrieval questions` first")?;
    Ok(serde_json::from_str(&text)?)
}

pub fn make(files: &[File], items: &[Item]) -> Result<Vec<Question>> {
    let functions: Vec<&Item> = items.iter().filter(|item| item.is_fn).collect();
    let mut questions = select(Kind::Meaning, meaning(files, &functions));
    questions.extend(select(Kind::Name, name(files, items)));
    questions.extend(select(Kind::Usage, usage(files, &functions)?));
    Ok(questions)
}

type Candidates = BTreeMap<String, Vec<Span>>;

/// Picks questions in an order that is fixed, but has nothing to do with the code.
fn select(kind: Kind, candidates: Candidates) -> Vec<Question> {
    let mut candidates: Vec<_> = candidates.into_iter().collect();
    candidates.sort_by_cached_key(|(text, _)| Sha256::digest(text).to_vec());
    let label = format!("{kind:?}").to_lowercase();
    eprintln!("{label}: {} candidates", candidates.len());
    let question = |(i, (text, answers))| Question {
        id: format!("{label}-{i:03}"),
        kind,
        split: if i < DEV { Split::Dev } else { Split::Test },
        text,
        answers,
    };
    let chosen = candidates.into_iter().take(DEV + TEST);
    chosen.enumerate().map(question).collect()
}

fn span(files: &[File], item: &Item) -> Span {
    Span {
        path: files[item.file].path.clone(),
        start: item.start,
        end: item.end,
    }
}

fn meaning(files: &[File], functions: &[&Item]) -> Candidates {
    let mut found = Candidates::new();
    for function in functions {
        let doc = function.doc(files).join(" ");
        let sentence = doc.split(". ").next().unwrap_or_default();
        let sentence = sentence.trim_end_matches('.');
        let words = sentence.split_whitespace().count();
        // A sentence with the function's name in it would be a question about a name.
        if (6..=40).contains(&words) && !sentence.contains(&function.name) {
            let answers = found.entry(sentence.to_owned()).or_default();
            answers.push(span(files, function));
        }
    }
    // Builders repeat the same sentence. Any of a few copies is an answer; many are too vague.
    found.retain(|_, answers| answers.len() <= 3);
    found
}

fn name(files: &[File], items: &[Item]) -> Candidates {
    let mut found = Candidates::new();
    for item in items {
        // Common words such as `new` or `path` are not a way to ask for one function.
        if item.name.contains('_') || item.name.chars().filter(|c| c.is_uppercase()).count() > 1 {
            let question = format!("Where is `{}` defined?", item.name);
            let answers = found.entry(question).or_default();
            answers.push(span(files, item));
        }
    }
    found.retain(|_, answers| answers.len() == 1);
    found
}

/// Finds the users of each function in an index by rust-analyzer, which resolves names and types as
/// the compiler does.
fn usage(files: &[File], functions: &[&Item]) -> Result<Candidates> {
    let index = scip_index()?;
    let paths: HashMap<&str, usize> = files.iter().map(|f| f.path.as_str()).zip(0..).collect();
    let enclosing = |file: usize, line: usize| {
        let around = functions
            .iter()
            .filter(|f| f.file == file && (f.start..=f.end).contains(&line));
        around.min_by_key(|f| f.end - f.start).copied()
    };

    let mut definitions: HashMap<&str, &Item> = HashMap::new();
    let mut references: Vec<(&str, &Item)> = Vec::new();
    for document in &index.documents {
        let Some(&file) = paths.get(document.relative_path.as_str()) else {
            continue;
        };
        for occurrence in &document.occurrences {
            let line = occurrence.range[0] as usize;
            let Some(function) = enclosing(file, line) else {
                continue;
            };
            if occurrence.symbol_roles & 1 == 1 {
                let symbol = occurrence.symbol.as_str();
                if symbol.ends_with(&format!("{}().", function.name)) {
                    definitions.insert(symbol, function);
                }
            } else {
                references.push((&occurrence.symbol, function));
            }
        }
    }

    let mut users: BTreeMap<String, BTreeSet<Span>> = BTreeMap::new();
    for (symbol, user) in references {
        if let Some(function) = definitions.get(symbol) {
            let position = (function.file, function.start);
            if position != (user.file, user.start) {
                let spans = users.entry(function.qualified()).or_default();
                spans.insert(span(files, user));
            }
        }
    }
    let mut names: HashMap<String, usize> = HashMap::new();
    for function in functions {
        *names.entry(function.qualified()).or_default() += 1;
    }
    let clear = users
        .into_iter()
        .filter(|(name, spans)| names[name] == 1 && spans.len() <= 8);
    let question = |(name, spans): (String, BTreeSet<Span>)| {
        let text = format!("Which functions use `{name}`?");
        (text, spans.into_iter().collect())
    };
    Ok(clear.map(question).collect())
}

/// Runs rust-analyzer on a workspace made of the crates.
fn scip_index() -> Result<scip::types::Index> {
    let packages = corpus::packages()?;
    let mut manifest = format!("[workspace]\nresolver = \"3\"\nmembers = {packages:?}\n");
    manifest += "[patch.crates-io]\n";
    for package in &packages {
        let (name, _) = package
            .rsplit_once('-')
            .context("package without version")?;
        manifest += &format!("{name} = {{ path = {package:?} }}\n");
    }
    fs::write(format!("{VENDOR}/Cargo.toml"), manifest)?;
    let mut analyzer = Command::new("rust-analyzer");
    analyzer.args(["scip", ".", "--output", "../index.scip"]);
    local_models::run(analyzer.current_dir(VENDOR))?;
    let bytes = fs::read("data/index.scip")?;
    Ok(scip::types::Index::parse_from_bytes(&bytes)?)
}
