//! Measures what is caught and what is a false alarm, on labeled documents and on real code.

use std::collections::BTreeMap;
use std::fs;
use std::ops::Range;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use guardrails::{Found, Kind, find, find_shapes};
use local_models::download;
use parquet::file::reader::{FileReader, SerializedFileReader};
use parquet::record::RowAccessor;

const USAGE: &str = "usage:
  measure fetch         download the documents
  measure dev [miss]    measure on development documents, and list what goes wrong
  measure test          measure on the test documents and on real code";

const URL: &str = "https://huggingface.co/datasets/gretelai/synthetic_pii_finance_multilingual/resolve/\
                   7b844d16738527a04264f50214cb426a4cea0897/data";
/// Synthetic documents from finance, with a label for each sensitive value (Apache-2.0).
const DEV: (&str, &str) = (
    "English_train-00000-of-00001.parquet",
    "2858af81ec59d8528f81059facb099ac33e6b47caf2501da3eac113bccfee9c7",
);
const TEST: (&str, &str) = (
    "English_test-00000-of-00001.parquet",
    "c02b06d3c5b7c375525136d6f74acc52ab8fc07fa863d0aa50734910ec0ef2ad",
);
const DEV_DOCUMENTS: usize = 6_000;
/// Downloaded with `retrieval fetch --code-only`.
const CODE: &str = "data/vendor";

type Finder = fn(&str) -> Vec<Found>;

struct Document {
    text: String,
    labels: Vec<(String, Range<usize>)>,
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let test = match args[..] {
        ["fetch"] => {
            return [DEV, TEST].iter().try_for_each(|(name, sha256)| {
                download(
                    &format!("{URL}/{name}"),
                    &format!("data/pii/{name}"),
                    sha256,
                )
            });
        }
        ["dev"] | ["dev", "miss"] => false,
        ["test"] => true,
        _ => bail!(USAGE),
    };
    let documents = load(
        if test { TEST.0 } else { DEV.0 },
        if test { usize::MAX } else { DEV_DOCUMENTS },
    )?;
    println!("{} documents\n", documents.len());
    println!(
        "Hidden: labeled values that were hidden completely. Alarms: values that were hidden without any label."
    );
    println!(
        "{:<12}{:>8}{:>22}{:>22}",
        "", "", "shape only", "with proof"
    );
    println!(
        "{:<12}{:>8}{:>12}{:>10}{:>12}{:>10}",
        "", "labels", "hidden", "alarms", "hidden", "alarms"
    );
    let finders: [Finder; 2] = [find_shapes, find];
    let results = [
        measure(&documents, finders[0], false),
        measure(&documents, finders[1], args.len() > 1),
    ];
    for kind in Kind::ALL {
        let [shapes, proof] = [0, 1].map(|i| results[i].get(&kind).copied().unwrap_or_default());
        println!(
            "{:<12}{:>8}{:>11.1}%{:>10}{:>11.1}%{:>10}",
            kind.label(),
            proof.labels,
            shapes.share(),
            shapes.alarms,
            proof.share(),
            proof.alarms
        );
    }
    for name in ["api_key", "password"] {
        let mut tally = Tally::default();
        for document in &documents {
            let found = find(&document.text);
            for (_, range) in document.labels.iter().filter(|(label, _)| label == name) {
                tally.labels += 1;
                tally.hidden += usize::from(covered(range, &found));
            }
        }
        println!(
            "  SECRET, {name}: {} of {} hidden, {:.1}%",
            tally.hidden,
            tally.labels,
            tally.share()
        );
    }
    println!("\nLabeled, but there is no rule for it. Hidden by luck:");
    let mut others: BTreeMap<&str, Tally> = BTreeMap::new();
    for document in &documents {
        let found = find(&document.text);
        for (label, range) in &document.labels {
            if kind_of(label).is_none() {
                let tally = others.entry(label).or_default();
                tally.labels += 1;
                tally.hidden += usize::from(covered(range, &found));
            }
        }
    }
    for (label, tally) in others {
        println!("  {label:<28}{:>7}{:>8.1}%", tally.labels, tally.share());
    }
    code(test, finders)
}

#[derive(Clone, Copy, Default)]
struct Tally {
    labels: usize,
    hidden: usize,
    alarms: usize,
}

impl Tally {
    fn share(&self) -> f64 {
        100.0 * self.hidden as f64 / self.labels.max(1) as f64
    }
}

fn measure(documents: &[Document], finder: Finder, list: bool) -> BTreeMap<Kind, Tally> {
    let mut tallies: BTreeMap<Kind, Tally> = BTreeMap::new();
    for Document { text, labels } in documents {
        let found = finder(text);
        for (label, range) in labels {
            let Some(kind) = kind_of(label).filter(|kind| is_real(*kind, &text[range.clone()]))
            else {
                continue;
            };
            let tally = tallies.entry(kind).or_default();
            tally.labels += 1;
            if covered(range, &found) {
                tally.hidden += 1;
            } else if list {
                println!("miss {label}: {:?}", around(text, range));
            }
        }
        for Found { kind, range } in &found {
            if !labels
                .iter()
                .any(|(_, label)| label.start < range.end && range.start < label.end)
            {
                tallies.entry(*kind).or_default().alarms += 1;
                if list {
                    println!("alarm {}: {:?}", kind.label(), around(text, range));
                }
            }
        }
    }
    tallies
}

fn covered(range: &Range<usize>, found: &[Found]) -> bool {
    found
        .iter()
        .any(|found| found.range.start <= range.start && range.end <= found.range.end)
}

fn around(text: &str, range: &Range<usize>) -> (String, String) {
    let start = text.ceil_char_boundary(range.start.saturating_sub(40));
    (
        text[start..range.start].to_owned(),
        text[range.clone()].to_owned(),
    )
}

fn kind_of(label: &str) -> Option<Kind> {
    Some(match label {
        "api_key" | "password" => Kind::Secret,
        "email" => Kind::Email,
        "iban" => Kind::Iban,
        "credit_card_number" => Kind::Card,
        "ssn" => Kind::Ssn,
        "ipv4" | "ipv6" => Kind::Ip,
        "date_of_birth" => Kind::BirthDate,
        "phone_number" => Kind::Phone,
        _ => return None,
    })
}

/// Some labels mark a blank such as `[your_email]`, or a number that is already hidden, such as `***-**-1234`.
fn is_real(kind: Kind, value: &str) -> bool {
    let digits = value.chars().filter(char::is_ascii_digit).count();
    match kind {
        Kind::Email => value.contains('@') && !value.contains(['[', '{']),
        Kind::Card => digits >= 12,
        Kind::Ssn => digits >= 9,
        Kind::Phone => digits >= 7,
        Kind::BirthDate => digits >= 3,
        _ => true,
    }
}

fn load(name: &str, limit: usize) -> Result<Vec<Document>> {
    let path = format!("data/pii/{name}");
    let file = fs::File::open(&path).with_context(|| format!("no {path}: run `measure fetch`"))?;
    let reader = SerializedFileReader::new(file)?;
    let mut documents = Vec::new();
    for row in reader.get_row_iter(None)?.take(limit) {
        let row = row?;
        let column = |name: &str| {
            row.get_column_iter()
                .position(|(column, _)| column == name)
                .context("no column")
        };
        let text = row.get_string(column("generated_text")?)?.clone();
        // The labels count characters, and Rust counts bytes.
        let bytes: Vec<usize> = text
            .char_indices()
            .map(|(i, _)| i)
            .chain([text.len()])
            .collect();
        let spans: serde_json::Value = serde_json::from_str(row.get_string(column("pii_spans")?)?)?;
        let mut labels = Vec::new();
        for span in spans.as_array().context("labels are not a list")? {
            let position = |end: &str| {
                span[end]
                    .as_u64()
                    .and_then(|i| bytes.get(i as usize))
                    .copied()
            };
            let (start, end) = position("start")
                .zip(position("end"))
                .context("a label is outside")?;
            labels.push((
                span["label"]
                    .as_str()
                    .context("a label has no name")?
                    .to_owned(),
                start..end,
            ));
        }
        documents.push(Document { text, labels });
    }
    ensure!(!documents.is_empty(), "no documents in {path}");
    Ok(documents)
}

/// Real code should hold no secrets, so every alarm is probably false. Half of the packages are for development.
fn code(test: bool, finders: [Finder; 2]) -> Result<()> {
    let mut packages: Vec<_> = fs::read_dir(CODE)
        .context("no code: run `retrieval fetch --code-only`")?
        .map(|entry| Ok(entry?.path()))
        .collect::<Result<_>>()?;
    packages.retain(|path| path.is_dir());
    packages.sort();
    let mut texts = Vec::new();
    for package in packages.iter().skip(usize::from(test)).step_by(2) {
        read(package, &mut texts)?;
    }
    let characters: usize = texts.iter().map(|(_, text)| text.len()).sum();
    println!(
        "\nReal code: {} files, {:.1} million bytes",
        texts.len(),
        characters as f64 / 1e6
    );
    for (name, finder) in ["shape only", "with proof"].into_iter().zip(finders) {
        let mut alarms: BTreeMap<Kind, usize> = BTreeMap::new();
        for (path, text) in &texts {
            for found in finder(text) {
                *alarms.entry(found.kind).or_default() += 1;
                if !test && name == "with proof" && found.kind != Kind::Email {
                    println!(
                        "    {path} {}: {:?}",
                        found.kind.label(),
                        around(text, &found.range)
                    );
                }
            }
        }
        let alarms: Vec<_> = alarms
            .iter()
            .map(|(kind, count)| format!("{} {count}", kind.label()))
            .collect();
        println!("  {name}: {}", alarms.join(", "));
    }
    Ok(())
}

fn read(dir: &Path, texts: &mut Vec<(String, String)>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            read(&path, texts)?;
        } else if path
            .extension()
            .is_some_and(|end| ["rs", "md", "toml", "json"].iter().any(|e| end == *e))
            && let Ok(text) = fs::read_to_string(&path)
        {
            texts.push((path.display().to_string(), text));
        }
    }
    Ok(())
}
