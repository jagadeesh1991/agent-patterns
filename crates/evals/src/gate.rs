use crate::{Estimate, Scores, difference};

/// What a change did to the score.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    /// A drop larger than the tolerance is ruled out.
    Pass(Estimate),
    /// The score dropped, and chance does not explain it.
    Regressed(Estimate),
    /// Neither can be said. More tasks or runs would help.
    Unclear(Estimate),
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum GateError {
    #[error("the baseline has no tasks")]
    Empty,
    /// Skipping them would let a change pass by not running the tasks it breaks.
    #[error("tasks of the baseline are missing: {0:?}")]
    Missing(Vec<String>),
}

/// Compares `current` with `baseline`. Tasks that only `current` has are ignored.
pub fn gate(baseline: &Scores, current: &Scores, tolerance: f64) -> Result<Verdict, GateError> {
    let missing = baseline.keys().filter(|task| !current.contains_key(*task));
    let missing: Vec<String> = missing.cloned().collect();
    if !missing.is_empty() {
        return Err(GateError::Missing(missing));
    }
    let change = difference(baseline, current).ok_or(GateError::Empty)?;
    Ok(if change.high < 0.0 {
        Verdict::Regressed(change)
    } else if change.low < -tolerance {
        Verdict::Unclear(change)
    } else {
        Verdict::Pass(change)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 100 tasks, of which the first `passed` pass.
    fn scores(passed: usize) -> Scores {
        let task = |i| (format!("{i:03}"), f64::from(u8::from(i < passed)));
        (0..100).map(task).collect()
    }

    #[test]
    fn tells_a_drop_from_noise() {
        let verdict = |now| gate(&scores(80), &scores(now), 0.02).unwrap();
        assert!(matches!(verdict(80), Verdict::Pass(_)));
        assert!(matches!(verdict(90), Verdict::Pass(_)));
        assert!(matches!(verdict(60), Verdict::Regressed(_)));
        assert!(matches!(verdict(78), Verdict::Unclear(_)));
    }

    #[test]
    fn a_task_cannot_be_dropped_to_pass() {
        let mut now = scores(80);
        now.remove("099");
        let error = gate(&scores(80), &now, 0.02).unwrap_err();
        assert_eq!(error, GateError::Missing(vec!["099".into()]));
        assert_eq!(gate(&Scores::new(), &now, 0.02), Err(GateError::Empty));
    }
}
