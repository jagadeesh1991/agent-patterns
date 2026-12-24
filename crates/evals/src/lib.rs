//! Scores with uncertainty, and a gate that fails when they drop.
//!
//! A [`Scores`] holds one number from 0 to 1 per task. If a task ran several times, that number is the
//! mean of its runs: repeated runs of one task are not independent samples, so they must not be
//! counted as extra tasks.

mod gate;
mod rng;
mod stats;

pub use gate::{GateError, Verdict, gate};
pub use stats::{Estimate, difference, mean};

use std::collections::BTreeMap;

/// The score of each task, by task id.
pub type Scores = BTreeMap<String, f64>;

/// Combines repeated runs into one score per task.
pub fn from_runs<'a>(runs: impl IntoIterator<Item = (&'a str, f64)>) -> Scores {
    let mut sums: BTreeMap<String, (f64, u32)> = BTreeMap::new();
    for (task, score) in runs {
        let (sum, count) = sums.entry(task.to_owned()).or_default();
        *sum += score;
        *count += 1;
    }
    let mean = |(task, (sum, count)): (String, (f64, u32))| (task, sum / f64::from(count));
    sums.into_iter().map(mean).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_runs_become_one_score() {
        let scores = from_runs([("a", 1.0), ("b", 0.0), ("a", 0.0), ("a", 1.0), ("a", 1.0)]);
        assert_eq!(scores.len(), 2);
        assert_eq!(scores["a"], 0.75);
    }
}
