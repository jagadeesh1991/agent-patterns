//! The ways to search that are compared.

use std::collections::{BTreeSet, HashMap};

use anyhow::Result;

use crate::{
    chunk::{self, Chunk},
    corpus::File,
    embed::{self, Embedder, Reranker},
    keyword::{Index, Terms},
    parse::Item,
    questions::Question,
};

/// How many results of each search are merged.
const MERGED: usize = 100;
/// How many results the reranker reads.
const RERANKED: usize = 30;
/// The usual constant of reciprocal rank fusion.
const RRF: f64 = 60.0;

/// A way to search, and what it found for each question: chunks, best first.
pub struct System {
    pub name: &'static str,
    pub chunks: Vec<Chunk>,
    pub ranked: Vec<Vec<usize>>,
}

/// Keyword search alone, which needs no model. Used by the regression gate.
pub fn keyword(files: &[File], items: &[Item], questions: &[Question], terms: Terms) -> System {
    let chunks = chunk::by_item(items);
    let index = Index::new(&texts(&chunks, files), terms);
    let ranked = questions.iter().map(|q| index.search(&q.text)).collect();
    System {
        name: KEYWORD,
        chunks,
        ranked,
    }
}

pub const KEYWORD: &str = "keyword";

/// All systems, each adding one idea to an earlier one.
pub fn all(files: &[File], items: &[Item], questions: &[Question]) -> Result<Vec<System>> {
    let embedder = Embedder::load()?;
    let queries: Vec<String> = questions.iter().map(|q| q.text.clone()).collect();
    let queries = embedder.embed(&queries)?;
    let by_vector = |chunks: &[Chunk]| -> Result<Vec<Vec<usize>>> {
        let vectors = embedder.embed(&texts(chunks, files))?;
        let search = |query: &Vec<f32>| embed::search(&vectors, query);
        Ok(queries.iter().map(search).collect())
    };

    let fixed = chunk::fixed(files);
    let basic = System {
        name: "basic",
        ranked: by_vector(&fixed)?,
        chunks: fixed,
    };

    let chunks = chunk::by_item(items);
    let code_aware = System {
        name: "code_aware",
        ranked: by_vector(&chunks)?,
        chunks: chunks.clone(),
    };
    let keyword = keyword(files, items, questions, Terms::SplitIdentifiers);
    let hybrid = System {
        name: "hybrid",
        ranked: merge(&code_aware.ranked, &keyword.ranked),
        chunks: chunks.clone(),
    };

    let chunks = chunk::with_context(chunks, files, items);
    let index = Index::new(&texts(&chunks, files), Terms::SplitIdentifiers);
    let by_keyword: Vec<_> = questions.iter().map(|q| index.search(&q.text)).collect();
    let contextual = System {
        name: "contextual",
        ranked: merge(&by_vector(&chunks)?, &by_keyword),
        chunks: chunks.clone(),
    };

    let reranked = System {
        name: "reranked",
        ranked: rerank(&texts(&chunks, files), questions, &contextual.ranked)?,
        chunks: chunks.clone(),
    };

    let graph = Graph::new(items, &chunks);
    let add_users = |(question, ranked): (&Question, &Vec<usize>)| graph.rank(question, ranked);
    let graph = System {
        name: "graph",
        ranked: questions
            .iter()
            .zip(&contextual.ranked)
            .map(add_users)
            .collect(),
        chunks,
    };
    Ok(vec![
        basic, code_aware, keyword, hybrid, contextual, reranked, graph,
    ])
}

/// Lets a model that reads the question and the code together put the best results in order.
fn rerank(
    texts: &[String],
    questions: &[Question],
    ranked: &[Vec<usize>],
) -> Result<Vec<Vec<usize>>> {
    let top = |ranked: &[usize]| ranked.len().min(RERANKED);
    let pairs: Vec<(&str, &str)> = questions
        .iter()
        .zip(ranked)
        .flat_map(|(question, ranked)| {
            let pair = |&chunk: &usize| (question.text.as_str(), texts[chunk].as_str());
            ranked[..top(ranked)].iter().map(pair)
        })
        .collect();
    let mut scores = Reranker::load()?.score(&pairs)?.into_iter();
    let one = |ranked: &Vec<usize>| {
        let (first, rest) = ranked.split_at(top(ranked));
        let mut first: Vec<(usize, f32)> = first.iter().copied().zip(scores.by_ref()).collect();
        first.sort_by(|a, b| b.1.total_cmp(&a.1));
        let first = first.into_iter().map(|(chunk, _)| chunk);
        first.chain(rest.iter().copied()).collect()
    };
    Ok(ranked.iter().map(one).collect())
}

fn texts(chunks: &[Chunk], files: &[File]) -> Vec<String> {
    chunks.iter().map(|chunk| chunk.text(files)).collect()
}

/// Merges two rankings for each question. Only positions count, because the scores of the two
/// searches can't be compared.
fn merge(a: &[Vec<usize>], b: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let one = |(a, b): (&Vec<usize>, &Vec<usize>)| {
        let mut scores: HashMap<usize, f64> = HashMap::new();
        for ranked in [a, b] {
            for (rank, &chunk) in ranked.iter().take(MERGED).enumerate() {
                *scores.entry(chunk).or_default() += 1.0 / (RRF + 1.0 + rank as f64);
            }
        }
        let mut merged: Vec<(usize, f64)> = scores.into_iter().collect();
        merged.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        merged.into_iter().map(|(chunk, _)| chunk).collect()
    };
    a.iter().zip(b).map(one).collect()
}

/// Which function calls which, by name. Unlike a compiler, it doesn't know the type of `x` in
/// `x.build()`, so it can include functions that call another `build`.
struct Graph<'a> {
    items: &'a [Item],
    chunks: &'a [Chunk],
    /// Callers by the name they call.
    callers: HashMap<&'a str, BTreeSet<usize>>,
}

impl<'a> Graph<'a> {
    fn new(items: &'a [Item], chunks: &'a [Chunk]) -> Self {
        let mut callers: HashMap<&str, BTreeSet<usize>> = HashMap::new();
        for (index, item) in items.iter().enumerate() {
            for call in &item.calls {
                callers.entry(&call.name).or_default().insert(index);
            }
        }
        Self {
            items,
            chunks,
            callers,
        }
    }

    /// Puts callers first if the question asks who uses a function. It leaves other questions alone.
    fn rank(&self, question: &Question, ranked: &[usize]) -> Vec<usize> {
        // Decided from the text, as it would be in use. `question.kind` is part of the answer key.
        let name = question.text.split('`').nth(1);
        let Some(name) = name.filter(|_| question.text.contains(" use ")) else {
            return ranked.to_vec();
        };
        let (owner, name) = match name.rsplit_once("::") {
            Some((owner, name)) => (Some(owner), name),
            None => (None, name),
        };
        let Some(callers) = self.callers.get(name) else {
            return ranked.to_vec();
        };
        let position: HashMap<usize, usize> = ranked.iter().copied().zip(0..).collect();
        let mut first: Vec<(u8, usize, usize)> = Vec::new();
        for (index, chunk) in self.chunks.iter().enumerate() {
            let Some(item) = chunk.item.filter(|item| callers.contains(item)) else {
                continue;
            };
            let item = &self.items[item];
            let calls = || item.calls.iter().filter(|call| call.name == name);
            // Best: `Glob::new()`. Then `x.new()` or `Self::new()`. Last: `Other::new()`.
            let is_exact = calls().any(|c| c.owner.as_deref() == owner);
            let own = |c: &str| c == "Self" && item.owner.as_deref() == owner;
            let class = if (owner.is_some() && is_exact)
                || calls().any(|c| c.owner.as_deref().is_some_and(own))
            {
                0
            } else if calls().any(|c| c.owner.is_none()) {
                1
            } else {
                2
            };
            let rank = position.get(&index).copied().unwrap_or(usize::MAX);
            first.push((class, rank, index));
        }
        first.sort();
        let first: Vec<usize> = first.into_iter().map(|(_, _, index)| index).collect();
        let rest = ranked
            .iter()
            .copied()
            .filter(|index| !first.contains(index));
        first.iter().copied().chain(rest).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merging_rewards_agreement() {
        let merged = merge(&[vec![1, 2, 3]], &[vec![4, 2, 5]]);
        assert_eq!(merged[0][0], 2);
        assert_eq!(merged[0].len(), 5);
    }
}
