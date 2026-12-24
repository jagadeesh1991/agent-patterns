use serde::{Deserialize, Serialize};

use crate::{Scores, rng::Rng};

const RESAMPLES: usize = 10_000;

/// A mean with its 95% interval.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Estimate {
    pub mean: f64,
    pub low: f64,
    pub high: f64,
}

/// The mean score. `None` if there are no tasks.
///
/// The interval comes from resampling tasks (a percentile bootstrap). It says how much the score
/// depends on which tasks were chosen. It is too narrow for fewer than about 20 tasks, and has no
/// width at all when every score is the same.
pub fn mean(scores: &Scores) -> Option<Estimate> {
    bootstrap(&scores.values().copied().collect::<Vec<_>>())
}

/// How much better `new` is than `old`, on the tasks that both have. `None` if there are none.
///
/// Comparing task by task removes the variation between easy and hard tasks. So this finds
/// differences that two separate intervals would hide.
pub fn difference(old: &Scores, new: &Scores) -> Option<Estimate> {
    let pairs = old
        .iter()
        .filter_map(|(task, a)| new.get(task).map(|b| b - a));
    bootstrap(&pairs.collect::<Vec<_>>())
}

fn bootstrap(values: &[f64]) -> Option<Estimate> {
    if values.is_empty() {
        return None;
    }
    let n = values.len();
    let mut rng = Rng(n as u64);
    let mut means: Vec<f64> = (0..RESAMPLES)
        .map(|_| (0..n).map(|_| values[rng.below(n)]).sum::<f64>() / n as f64)
        .collect();
    means.sort_by(f64::total_cmp);
    Some(Estimate {
        mean: values.iter().sum::<f64>() / n as f64,
        low: means[RESAMPLES * 25 / 1000],
        high: means[RESAMPLES * 975 / 1000 - 1],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scores(values: impl IntoIterator<Item = f64>) -> Scores {
        let named = |(i, v): (usize, f64)| (format!("{i:04}"), v);
        values.into_iter().enumerate().map(named).collect()
    }

    #[test]
    fn interval_matches_the_textbook() {
        // 50 of 100: the normal approximation gives 0.5 ± 0.098.
        let e = mean(&scores((0..100).map(|i| f64::from(i % 2)))).unwrap();
        assert_eq!(e.mean, 0.5);
        assert!((e.low - 0.402).abs() < 0.015, "{e:?}");
        assert!((e.high - 0.598).abs() < 0.015, "{e:?}");
    }

    #[test]
    fn interval_covers_the_truth_about_95_percent_of_the_time() {
        let mut rng = Rng(7);
        let covered = (0..200).filter(|_| {
            let sample = (0..60).map(|_| f64::from(u8::from(rng.below(10) < 3)));
            let e = mean(&scores(sample.collect::<Vec<_>>())).unwrap();
            e.low <= 0.3 && 0.3 <= e.high
        });
        let covered = covered.count();
        assert!((180..=199).contains(&covered), "{covered} of 200");
    }

    #[test]
    fn pairing_finds_what_separate_intervals_hide() {
        // Hard and easy tasks, and each improves a little.
        let old = scores((0..40).map(|i| f64::from(i) / 50.0));
        let new = scores((0..40).map(|i| f64::from(i) / 50.0 + 0.05));
        assert!(mean(&old).unwrap().high > mean(&new).unwrap().low);
        assert!(difference(&old, &new).unwrap().low > 0.0);
    }

    #[test]
    fn nothing_in_common_is_not_a_result() {
        assert_eq!(mean(&Scores::new()), None);
        let other = Scores::from([("x".to_owned(), 1.0)]);
        assert_eq!(difference(&scores([1.0]), &other), None);
    }
}
