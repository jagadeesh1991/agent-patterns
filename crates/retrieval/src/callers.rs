//! Compares the caller lookup of the MCP server with grep, on the questions about users of a function.

use std::collections::BTreeSet;

use code_index::{
    File,
    calls::{self, Fit},
    parse::Item,
};
use evals::Scores;

use crate::questions::{Kind, Question};

/// What one way of asking gives, for each question.
pub struct Way {
    pub name: &'static str,
    /// Share of the true callers that are in the answer.
    pub found: Scores,
    /// Share of the functions in the answer that are true callers. Only for questions that got one.
    pub right: Scores,
}

type Functions = BTreeSet<usize>;
type Ask<'a> = Box<dyn Fn(&str) -> Functions + 'a>;

pub fn compare(files: &[File], items: &[Item], questions: &[Question]) -> Vec<Way> {
    let lookup = |name: &str, worst: Fit| -> Functions {
        let (owner, name) = calls::split(name);
        let found = calls::lookup(items, owner, name).into_iter();
        found.filter(|c| c.0 <= worst).map(|c| c.1).collect()
    };
    let ways: [(&str, Ask); 4] = [
        (
            "grep `Type::name`",
            Box::new(|name| grep(files, items, name)),
        ),
        (
            "grep `name`",
            Box::new(|name| grep(files, items, calls::split(name).1)),
        ),
        (
            "find_callers, sure",
            Box::new(|name| lookup(name, Fit::Named)),
        ),
        (
            "find_callers, all",
            Box::new(|name| lookup(name, Fit::Method)),
        ),
    ];
    let questions: Vec<&Question> = questions.iter().filter(|q| q.kind == Kind::Usage).collect();
    let way = |(name, ask): (&'static str, Ask)| {
        let (mut found, mut right) = (Scores::new(), Scores::new());
        for question in &questions {
            let function = question.text.split('`').nth(1).unwrap_or_default();
            let answer = without_definition(ask(function), items, function);
            let truth: Functions = (0..items.len())
                .filter(|&i| is_answer(&items[i], files, question))
                .collect();
            let hits = answer.intersection(&truth).count() as f64;
            found.insert(question.id.clone(), hits / truth.len().max(1) as f64);
            if !answer.is_empty() {
                right.insert(question.id.clone(), hits / answer.len() as f64);
            }
        }
        Way { name, found, right }
    };
    ways.into_iter().map(way).collect()
}

fn is_answer(item: &Item, files: &[File], question: &Question) -> bool {
    let is = |a: &crate::questions::Span| a.path == files[item.file].path && a.start == item.start;
    item.is_fn && question.answers.iter().any(is)
}

/// The function itself is not a caller that anyone asks for. The answer key leaves it out, too.
fn without_definition(mut answer: Functions, items: &[Item], function: &str) -> Functions {
    answer.retain(|&i| items[i].qualified() != function);
    answer
}

/// The functions that have a line with this text as a whole word, as a reader of `grep -w` sees them.
fn grep(files: &[File], items: &[Item], text: &str) -> Functions {
    let is_hit = |item: &&(usize, &Item)| {
        let lines = &files[item.1.file].lines[item.1.start..=item.1.end];
        lines.iter().any(|line| has_word(line, text))
    };
    let functions = items.iter().enumerate().filter(|(_, item)| item.is_fn);
    let found: Vec<(usize, &Item)> = functions.collect();
    found.iter().filter(is_hit).map(|hit| hit.0).collect()
}

fn has_word(line: &str, word: &str) -> bool {
    let is_part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    line.match_indices(word).any(|(at, _)| {
        let (before, after) = (&line[..at], &line[at + word.len()..]);
        !is_part(before.chars().next_back()) && !is_part(after.chars().next())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_words_only() {
        assert!(has_word("Glob::new(x)", "new"));
        assert!(has_word("renew new", "new"));
        assert!(!has_word("renew new_glob", "new"));
    }
}
