//! Scores what a system found.

use std::collections::BTreeSet;

use evals::Scores;

use crate::{
    corpus::File,
    questions::{Question, Span},
    systems::System,
};

/// What is given to the model for one question, in characters: about 2,000 tokens.
///
/// A budget, and not a number of chunks, because otherwise larger chunks would win by being larger.
pub const BUDGET: usize = 8_000;
/// A function counts as found if this many of its first lines are there, or all if it is shorter.
/// Enough to see what it is; the rest can be read from the file.
const LINES_NEEDED: usize = 10;

/// For each question, the share of its answers that fit into the budget.
pub fn score(system: &System, files: &[File], questions: &[Question]) -> Scores {
    let one = |(question, ranked): (&Question, &Vec<usize>)| {
        let seen = read(system, files, ranked);
        let found = question
            .answers
            .iter()
            .filter(|a| is_found(a, files, &seen));
        let share = found.count() as f64 / question.answers.len() as f64;
        // Copies of one sentence are alternatives. Users of a function are all wanted.
        let is_any = question.kind == crate::questions::Kind::Meaning;
        let score = if is_any && share > 0.0 { 1.0 } else { share };
        (question.id.clone(), score)
    };
    questions.iter().zip(&system.ranked).map(one).collect()
}

/// The lines that fit into the budget. No line is counted twice.
fn read(system: &System, files: &[File], ranked: &[usize]) -> BTreeSet<(usize, usize)> {
    let mut seen = BTreeSet::new();
    let mut used = 0;
    for chunk in ranked.iter().map(|&index| &system.chunks[index]) {
        used += chunk.context.len();
        for line in chunk.start..=chunk.end {
            let Some(text) = files[chunk.file].visible(line) else {
                continue;
            };
            if seen.contains(&(chunk.file, line)) {
                continue;
            }
            used += text.len() + 1;
            if used > BUDGET {
                return seen;
            }
            seen.insert((chunk.file, line));
        }
    }
    seen
}

fn is_found(answer: &Span, files: &[File], seen: &BTreeSet<(usize, usize)>) -> bool {
    let Some(file) = files.iter().position(|file| file.path == answer.path) else {
        return false;
    };
    let mut lines = (answer.start..=answer.end).filter(|&line| files[file].visible(line).is_some());
    lines
        .by_ref()
        .take(LINES_NEEDED)
        .all(|line| seen.contains(&(file, line)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        chunk::Chunk,
        questions::{Kind, Split},
    };

    #[test]
    fn only_what_fits_counts() {
        let files = [File {
            path: "a.rs".into(),
            lines: vec!["x".repeat(99); 200],
        }];
        let chunk = |start: usize| Chunk {
            file: 0,
            start,
            end: start + 39,
            context: String::new(),
            item: None,
        };
        let question = |answers: &[usize]| Question {
            id: "q".into(),
            kind: Kind::Usage,
            split: Split::Dev,
            text: String::new(),
            answers: answers
                .iter()
                .map(|&start| Span {
                    path: "a.rs".into(),
                    start,
                    end: start + 20,
                })
                .collect(),
        };
        let system = |ranked: &[usize]| System {
            name: "test",
            chunks: vec![chunk(0), chunk(40), chunk(80), chunk(20)],
            ranked: vec![ranked.to_vec()],
        };
        // 80 lines of 100 characters fit.
        let score = |ranked: &[usize], answers: &[usize]| {
            score(&system(ranked), &files, &[question(answers)])["q"]
        };
        assert_eq!(score(&[0, 1, 2], &[0]), 1.0);
        assert_eq!(score(&[0, 1, 2], &[80]), 0.0);
        assert_eq!(score(&[0, 1, 2], &[0, 80]), 0.5);
        // Only 5 of the first 10 lines.
        assert_eq!(score(&[0], &[35]), 0.0);
        // Overlapping lines are paid for once, so the third chunk still fits.
        assert_eq!(score(&[0, 3, 1], &[60]), 1.0);
    }
}
