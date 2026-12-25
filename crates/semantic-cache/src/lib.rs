//! Reuses answers for questions that mean the same, and refuses when that is not safe.
//!
//! A wrong hit is worse than a miss: a miss costs a model call, but a wrong hit gives a person the answer
//! to another question, and nothing looks broken. So a hit has to pass three tests:
//!
//! 1. [`Scope`]: everything except the question is exactly the same, including who asks.
//! 2. The vectors of the two questions are similar enough.
//! 3. [`differs`]: no number, name, negation or opposite tells them apart.

mod differs;
mod scope;

use std::collections::HashMap;
use std::time::{Duration, Instant};

pub use differs::{Difference, differs, normal};
pub use scope::{Scope, Unsuitable};

#[derive(Clone, Copy, Debug)]
pub struct Policy {
    /// The lowest similarity for a hit, from -1 to 1.
    pub threshold: f32,
    pub max_age: Duration,
    /// Per scope. The oldest entry makes room.
    pub max_entries: usize,
}

struct Entry<A> {
    question: String,
    vector: Vec<f32>,
    answer: A,
    since: Instant,
}

#[derive(Debug, PartialEq)]
pub enum Lookup<'a, A> {
    /// `question` is the earlier one, so that a person can check the match.
    Hit {
        answer: &'a A,
        question: &'a str,
        similarity: f32,
    },
    /// The nearest question was similar enough, but this difference made it unsafe.
    Refused {
        question: &'a str,
        difference: Difference,
    },
    Miss,
}

pub struct Cache<A> {
    policy: Policy,
    scopes: HashMap<Scope, Vec<Entry<A>>>,
}

impl<A> Cache<A> {
    pub fn new(policy: Policy) -> Self {
        Self {
            policy,
            scopes: HashMap::new(),
        }
    }

    /// Vectors must have length 1. `now` is a parameter so that tests don't have to wait.
    pub fn look_up(
        &self,
        scope: &Scope,
        question: &str,
        vector: &[f32],
        now: Instant,
    ) -> Lookup<'_, A> {
        let mut refused = Lookup::Miss;
        let fresh =
            |entry: &&Entry<A>| now.saturating_duration_since(entry.since) <= self.policy.max_age;
        let similarity = |entry: &Entry<A>| {
            entry
                .vector
                .iter()
                .zip(vector)
                .map(|(a, b)| a * b)
                .sum::<f32>()
        };
        let mut near: Vec<_> = self
            .scopes
            .get(scope)
            .into_iter()
            .flatten()
            .filter(fresh)
            .collect();
        near.sort_by(|a, b| similarity(b).total_cmp(&similarity(a)));
        for entry in near {
            let similarity = similarity(entry);
            if similarity < self.policy.threshold {
                break;
            }
            match differs(&entry.question, question) {
                None => {
                    return Lookup::Hit {
                        answer: &entry.answer,
                        question: &entry.question,
                        similarity,
                    };
                }
                Some(difference) if matches!(refused, Lookup::Miss) => {
                    refused = Lookup::Refused {
                        question: &entry.question,
                        difference,
                    };
                }
                Some(_) => {}
            }
        }
        refused
    }

    pub fn insert(
        &mut self,
        scope: Scope,
        question: String,
        vector: Vec<f32>,
        answer: A,
        now: Instant,
    ) {
        let entries = self.scopes.entry(scope).or_default();
        entries.retain(|entry| now.saturating_duration_since(entry.since) <= self.policy.max_age);
        if entries.len() >= self.policy.max_entries.max(1) {
            entries.remove(0);
        }
        entries.push(Entry {
            question,
            vector,
            answer,
            since: now,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const POLICY: Policy = Policy {
        threshold: 0.9,
        max_age: Duration::from_secs(60),
        max_entries: 2,
    };

    fn scope(team: &str) -> Scope {
        let body =
            json!({"model": "m", "max_tokens": 9, "messages": [{"role": "user", "content": "?"}]});
        Scope::of(team, &body).unwrap().0
    }

    /// Two numbers are enough for a vector here.
    fn vector(angle: f32) -> Vec<f32> {
        vec![angle.cos(), angle.sin()]
    }

    fn cache(now: Instant) -> Cache<&'static str> {
        let mut cache = Cache::new(POLICY);
        cache.insert(
            scope("a"),
            "How do I sort a list?".into(),
            vector(0.0),
            "sort()",
            now,
        );
        cache
    }

    #[test]
    fn a_similar_question_gets_the_answer_and_the_earlier_question() {
        let now = Instant::now();
        let cache = cache(now);
        let hit = cache.look_up(&scope("a"), "How can I sort a list?", &vector(0.1), now);
        assert!(matches!(
            hit,
            Lookup::Hit {
                answer: &"sort()",
                question: "How do I sort a list?",
                ..
            }
        ));
        assert_eq!(
            cache.look_up(&scope("a"), "How can I sort a list?", &vector(1.0), now),
            Lookup::Miss
        );
    }

    #[test]
    fn a_difference_that_vectors_miss_is_refused() {
        let now = Instant::now();
        let cache = cache(now);
        let answer = cache.look_up(&scope("a"), "How do I not sort a list?", &vector(0.01), now);
        assert!(matches!(
            answer,
            Lookup::Refused {
                difference: Difference::Negation,
                ..
            }
        ));
    }

    #[test]
    fn a_worse_match_can_win_if_the_best_is_unsafe() {
        let now = Instant::now();
        let mut cache = cache(now);
        cache.insert(
            scope("a"),
            "How do I sort 2 lists?".into(),
            vector(0.2),
            "twice",
            now,
        );
        let hit = cache.look_up(
            &scope("a"),
            "How do I sort 2 lists quickly?",
            &vector(0.0),
            now,
        );
        assert!(matches!(
            hit,
            Lookup::Hit {
                answer: &"twice",
                ..
            }
        ));
    }

    #[test]
    fn another_team_and_old_answers_are_out_of_reach() {
        let now = Instant::now();
        let cache = cache(now);
        let ask = |team, at| cache.look_up(&scope(team), "How do I sort a list?", &vector(0.0), at);
        assert_eq!(ask("b", now), Lookup::Miss);
        assert_eq!(ask("a", now + Duration::from_secs(61)), Lookup::Miss);
    }

    #[test]
    fn it_does_not_grow_without_end() {
        let now = Instant::now();
        let mut cache = cache(now);
        for angle in [0.5, 1.0, 1.5] {
            cache.insert(scope("a"), "Another?".into(), vector(angle), "x", now);
        }
        assert_eq!(cache.scopes[&scope("a")].len(), 2);
        assert_eq!(
            cache.look_up(&scope("a"), "How do I sort a list?", &vector(0.0), now),
            Lookup::Miss
        );
    }
}
