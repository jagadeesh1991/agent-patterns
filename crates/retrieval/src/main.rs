//! Compares ways to find code, on the same questions.

mod callers;
mod corpus;
mod embed;
mod questions;
mod score;
mod systems;

use std::{collections::BTreeMap, fs, process::ExitCode};

use anyhow::{Context, Result, bail};
use code_index::{
    File,
    keyword::Terms,
    parse::{self, Item},
};
use evals::{Estimate, Scores, Verdict};
use serde::{Deserialize, Serialize};

use questions::{Kind, Question, Split};
use systems::System;

const USAGE: &str = "usage:
  retrieval fetch [--code-only]   download the code and the models
  retrieval questions             make the questions again (needs rust-analyzer)
  retrieval dev                   compare all systems on the development questions
  retrieval test                  compare all systems on the test questions, and save the result
  retrieval callers <dev|test>    compare the caller lookup of the MCP server with grep
  retrieval gate [--sabotage]     fail if keyword search got worse than the saved result";

const RESULTS: &str = "results/retrieval.json";
/// The largest drop that is accepted without proof, as a share of questions.
const TOLERANCE: f64 = 0.02;
const KINDS: [Kind; 3] = [Kind::Meaning, Kind::Name, Kind::Usage];

/// Each system and the simpler one that it is compared with.
const STEPS: [(&str, &str); 6] = [
    ("code_aware", "basic"),
    ("keyword", "code_aware"),
    ("hybrid", "keyword"),
    ("contextual", "hybrid"),
    ("reranked", "contextual"),
    ("graph", "contextual"),
];

#[derive(Deserialize, Serialize)]
struct Results {
    corpus: Corpus,
    budget_chars: usize,
    systems: Vec<SystemResult>,
}

#[derive(Deserialize, Serialize)]
struct Corpus {
    files: usize,
    lines: usize,
    chars: usize,
}

#[derive(Deserialize, Serialize)]
struct SystemResult {
    name: String,
    /// Share of answers found, for each kind of question.
    found: BTreeMap<Kind, Estimate>,
    compared_with: Option<String>,
    change: BTreeMap<Kind, Estimate>,
    scores: Scores,
}

fn main() -> Result<ExitCode> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["fetch"] => corpus::fetch(true)?,
        ["fetch", "--code-only"] => corpus::fetch(false)?,
        ["questions"] => {
            let (files, items) = code()?;
            let questions = questions::make(&files, &items)?;
            let json = serde_json::to_string_pretty(&questions)? + "\n";
            fs::write(questions::QUESTIONS, json)?;
        }
        ["dev"] => print(&compare(Split::Dev)?),
        ["test"] => {
            let results = compare(Split::Test)?;
            print(&results);
            fs::write(RESULTS, serde_json::to_string_pretty(&results)? + "\n")?;
        }
        ["callers", "dev"] => callers(Split::Dev)?,
        ["callers", "test"] => callers(Split::Test)?,
        ["gate"] => return gate(Terms::SplitIdentifiers),
        ["gate", "--sabotage"] => return gate(Terms::WholeWords),
        _ => bail!("{USAGE}"),
    }
    Ok(ExitCode::SUCCESS)
}

fn code() -> Result<(Vec<File>, Vec<Item>)> {
    let files = corpus::load()?;
    let items = parse::items(&files)?;
    Ok((files, items))
}

fn questions(split: Split) -> Result<Vec<Question>> {
    let mut questions = questions::load()?;
    questions.retain(|question| question.split == split);
    Ok(questions)
}

fn compare(split: Split) -> Result<Results> {
    let (files, items) = code()?;
    let questions = questions(split)?;
    let systems = systems::all(&files, &items, &questions)?;
    let scored: Vec<(&str, Scores)> = systems
        .iter()
        .map(|system: &System| (system.name, score::score(system, &files, &questions)))
        .collect();
    let result = |(name, scores): &(&str, Scores)| {
        let previous = STEPS.iter().find(|(new, _)| new == name).map(|step| step.1);
        let old = previous.and_then(|p| scored.iter().find(|(name, _)| *name == p));
        let by_kind = |estimate: &dyn Fn(Kind) -> Option<Estimate>| {
            KINDS
                .iter()
                .filter_map(|&kind| Some((kind, estimate(kind)?)))
                .collect()
        };
        SystemResult {
            name: (*name).to_owned(),
            found: by_kind(&|kind| evals::mean(&only(scores, kind, &questions))),
            compared_with: previous.map(str::to_owned),
            change: by_kind(&|kind| {
                let old = only(&old?.1, kind, &questions);
                evals::difference(&old, &only(scores, kind, &questions))
            }),
            scores: scores.clone(),
        }
    };
    let visible = |file: &File| {
        let lines = (0..file.lines.len()).filter_map(|line| file.visible(line));
        lines.map(|line| line.len() + 1).collect::<Vec<_>>()
    };
    let lines: Vec<usize> = files.iter().flat_map(visible).collect();
    Ok(Results {
        corpus: Corpus {
            files: files.len(),
            lines: lines.len(),
            chars: lines.iter().sum(),
        },
        budget_chars: score::BUDGET,
        systems: scored.iter().map(result).collect(),
    })
}

fn callers(split: Split) -> Result<()> {
    let (files, items) = code()?;
    println!(
        "{:<22}{:>18}{:>18}{:>10}",
        "", "callers found", "answers right", "answered"
    );
    for way in callers::compare(&files, &items, &questions(split)?) {
        let cell = |scores: &Scores| {
            let e = evals::mean(scores).context("no questions")?;
            let percent = |x: f64| format!("{:.0}", x * 100.0);
            let range = format!("({}–{})", percent(e.low), percent(e.high));
            Ok::<_, anyhow::Error>(format!("{}% {range}", percent(e.mean)))
        };
        println!(
            "{:<22}{:>18}{:>18}{:>10}",
            way.name,
            cell(&way.found)?,
            cell(&way.right)?,
            way.right.len()
        );
    }
    Ok(())
}

fn only(scores: &Scores, kind: Kind, questions: &[Question]) -> Scores {
    let of_kind = questions.iter().filter(|question| question.kind == kind);
    of_kind
        .map(|question| (question.id.clone(), scores[&question.id]))
        .collect()
}

fn print(results: &Results) {
    let Corpus {
        files,
        lines,
        chars,
    } = results.corpus;
    println!("{files} files, {lines} lines, {chars} characters without doc comments\n");
    println!("| System | Meaning | Name | Usage |\n|---|---|---|---|");
    for system in &results.systems {
        let cell = |kind| {
            let Estimate { mean, low, high } = system.found[&kind];
            let percent = |x: f64| (100.0 * x).round();
            format!("{}% ({}–{})", percent(mean), percent(low), percent(high))
        };
        let cells = KINDS.map(cell).join(" | ");
        println!("| {} | {cells} |", system.name);
    }
    println!("\n| Change, in points | Meaning | Name | Usage |\n|---|---|---|---|");
    for system in &results.systems {
        let Some(old) = &system.compared_with else {
            continue;
        };
        let cells = KINDS.map(|kind| points(&system.change[&kind])).join(" | ");
        println!("| {old} → {} | {cells} |", system.name);
    }
}

fn points(change: &Estimate) -> String {
    let Estimate { mean, low, high } = change;
    format!(
        "{:+.0} ({:+.0} to {:+.0})",
        100.0 * mean,
        100.0 * low,
        100.0 * high
    )
}

fn gate(terms: Terms) -> Result<ExitCode> {
    let saved = fs::read_to_string(RESULTS).context("no saved result")?;
    let saved: Results = serde_json::from_str(&saved)?;
    let mut systems = saved.systems.into_iter();
    let baseline = systems
        .find(|system| system.name == systems::KEYWORD)
        .context("the saved result has no keyword search")?;

    let (files, items) = code()?;
    let questions = questions(Split::Test)?;
    let system = systems::keyword(&files, &items, &questions, terms);
    let current = score::score(&system, &files, &questions);
    let (label, change, code) = match evals::gate(&baseline.scores, &current, TOLERANCE)? {
        Verdict::Pass(change) => ("pass", change, ExitCode::SUCCESS),
        Verdict::Unclear(change) => ("unclear, treated as failure", change, ExitCode::FAILURE),
        Verdict::Regressed(change) => ("REGRESSED", change, ExitCode::FAILURE),
    };
    println!(
        "keyword search: {label}, change in points {}",
        points(&change)
    );
    Ok(code)
}
