//! Keyword search with BM25.

use std::collections::HashMap;

const K1: f64 = 1.2;
const B: f64 = 0.75;

/// How text becomes search terms.
#[derive(Clone, Copy, PartialEq)]
pub enum Terms {
    /// `WalkBuilder` gives `walkbuilder`, `walk` and `builder`.
    SplitIdentifiers,
    /// `WalkBuilder` gives only `walkbuilder`. Exists to test the regression gate.
    WholeWords,
}

pub struct Index {
    terms: Terms,
    /// For each term, the documents that have it, and how often.
    postings: HashMap<String, Vec<(usize, f64)>>,
    lengths: Vec<f64>,
    average: f64,
}

impl Index {
    pub fn new(documents: &[String], terms: Terms) -> Self {
        let mut postings: HashMap<String, Vec<(usize, f64)>> = HashMap::new();
        let mut lengths = Vec::new();
        for (document, text) in documents.iter().enumerate() {
            let mut counts: HashMap<String, f64> = HashMap::new();
            let found = split(text, terms);
            lengths.push(found.len() as f64);
            for term in found {
                *counts.entry(term).or_default() += 1.0;
            }
            for (term, count) in counts {
                postings.entry(term).or_default().push((document, count));
            }
        }
        let average = lengths.iter().sum::<f64>() / lengths.len().max(1) as f64;
        Self {
            terms,
            postings,
            lengths,
            average,
        }
    }

    /// Documents that share a term with the query, best first.
    pub fn search(&self, query: &str) -> Vec<usize> {
        let mut scores: HashMap<usize, f64> = HashMap::new();
        let mut terms = split(query, self.terms);
        terms.sort();
        terms.dedup();
        for term in terms {
            let Some(postings) = self.postings.get(&term) else {
                continue;
            };
            let (n, df) = (self.lengths.len() as f64, postings.len() as f64);
            let idf = (1.0 + (n - df + 0.5) / (df + 0.5)).ln();
            for &(document, count) in postings {
                let norm = 1.0 - B + B * self.lengths[document] / self.average;
                *scores.entry(document).or_default() +=
                    idf * count * (K1 + 1.0) / (count + K1 * norm);
            }
        }
        let mut ranked: Vec<(usize, f64)> = scores.into_iter().collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        ranked.into_iter().map(|(document, _)| document).collect()
    }
}

fn split(text: &str, terms: Terms) -> Vec<String> {
    let mut found = Vec::new();
    for word in text.split(|c: char| !c.is_alphanumeric() && c != '_') {
        if word.is_empty() {
            continue;
        }
        found.push(word.to_lowercase());
        if terms == Terms::SplitIdentifiers {
            let parts = parts(word);
            if parts.len() > 1 {
                found.extend(parts);
            }
        }
    }
    found
}

/// Splits `snake_case` and `CamelCase`.
fn parts(word: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut previous_lower = false;
    for c in word.chars() {
        if c == '_' || (c.is_uppercase() && previous_lower) {
            parts.push(String::new());
        }
        if c != '_' {
            parts.last_mut().unwrap().extend(c.to_lowercase());
        }
        previous_lower = c.is_lowercase() || c.is_numeric();
    }
    parts.retain(|part| !part.is_empty());
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_found_whole_and_in_parts() {
        let terms = split("WalkBuilder::max_depth(x)", Terms::SplitIdentifiers);
        let expected = [
            "walkbuilder",
            "walk",
            "builder",
            "max_depth",
            "max",
            "depth",
            "x",
        ];
        assert_eq!(terms, expected);
    }

    #[test]
    fn rare_terms_count_more_and_long_documents_less() {
        let documents = [
            "the walk",
            "the the the glob",
            "the walk and many other words here",
        ];
        let documents: Vec<String> = documents.iter().map(|d| (*d).to_owned()).collect();
        let index = Index::new(&documents, Terms::SplitIdentifiers);
        assert_eq!(index.search("the glob")[0], 1);
        assert_eq!(index.search("walk"), [0, 2]);
        assert!(index.search("absent").is_empty());
    }
}
