//! Permissions that an agent earns with evidence, and loses with mistakes.
//!
//! For each kind of work, a person first checks everything. Each check is evidence for or against the claim "the
//! error rate is below the limit". Once the evidence is strong enough, the agent may act alone for this kind, and a
//! random sample is still checked. A mistake weighs much more than a success, so one takes the permission away.
//!
//! The evidence is a likelihood ratio (Wald, 1945): how much better do the results fit a good agent than one that is
//! exactly at the limit? If the agent is at the limit or worse, the chance that the ratio *ever* reaches `1 / doubt` is
//! at most `doubt`. That holds although it is looked at after every single check. A confidence interval doesn't allow
//! that: whoever looks often enough sees a good one by luck.

use std::collections::BTreeMap;

/// What has to be shown before the agent may act alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Terms {
    /// The highest share of mistakes that is acceptable.
    pub limit: f64,
    /// The share of mistakes of an agent that deserves the permission. Lower than `limit`.
    pub good: f64,
    /// The accepted chance that an agent at the limit, or worse, ever gets the permission.
    pub doubt: f64,
    /// The share of work that is still checked after that.
    pub sample: f64,
}

impl Terms {
    /// `None` if the numbers make no sense together.
    pub fn new(limit: f64, good: f64, doubt: f64, sample: f64) -> Option<Self> {
        let share = |x: f64| x > 0.0 && x < 1.0;
        (share(limit)
            && share(good)
            && good < limit
            && share(doubt)
            && (0.0..=1.0).contains(&sample))
        .then_some(Self {
            limit,
            good,
            doubt,
            sample,
        })
    }

    /// The evidence that is needed, as a logarithm.
    fn needed(&self) -> f64 {
        -self.doubt.ln()
    }

    fn weight(&self, correct: bool) -> f64 {
        if correct {
            ((1.0 - self.good) / (1.0 - self.limit)).ln()
        } else {
            (self.good / self.limit).ln()
        }
    }

    /// How many correct results in a row lead to the permission, starting from nothing.
    pub fn first_checks(&self) -> u32 {
        (self.needed() / self.weight(true)).ceil() as u32
    }
}

/// The evidence for one kind of work.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Evidence {
    /// Logarithm of the likelihood ratio.
    log: f64,
    pub correct: u32,
    pub wrong: u32,
}

impl Evidence {
    fn add(&mut self, terms: &Terms, correct: bool) {
        if correct {
            self.correct += 1;
        } else {
            self.wrong += 1;
        }
        // Not more than needed. Otherwise a long good time would pay for many later mistakes. Less evidence than the
        // real ratio keeps the promise in the module text.
        self.log = (self.log + terms.weight(correct)).min(terms.needed());
    }

    /// From 0 to 1, where 1 means enough. Below zero after mistakes.
    pub fn progress(&self, terms: &Terms) -> f64 {
        self.log / terms.needed()
    }
}

/// What happens with one piece of work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// A person checks it before it takes effect.
    Person,
    /// It takes effect. A person checks it afterwards.
    Sample,
    /// It takes effect.
    Alone,
}

/// The permissions for all kinds of work.
///
/// The kind has to come from a trusted record. An agent that names the kind itself could choose one that it has the
/// permission for, and so could anybody who can put text in front of it.
#[derive(Clone, Debug)]
pub struct Trust<K> {
    terms: Terms,
    kinds: BTreeMap<K, Evidence>,
}

impl<K: Ord + Clone> Trust<K> {
    pub fn new(terms: Terms) -> Self {
        Self {
            terms,
            kinds: BTreeMap::new(),
        }
    }

    pub fn evidence(&self, kind: &K) -> Evidence {
        self.kinds.get(kind).copied().unwrap_or_default()
    }

    pub fn may_act(&self, kind: &K) -> bool {
        // The sum of many logarithms can end a hair below the limit.
        self.evidence(kind).progress(&self.terms) >= 1.0 - 1e-9
    }

    /// `draw` is a random number from 0 to 1. The agent must not be able to predict it.
    pub fn route(&self, kind: &K, draw: f64) -> Route {
        if !self.may_act(kind) {
            Route::Person
        } else if draw < self.terms.sample {
            Route::Sample
        } else {
            Route::Alone
        }
    }

    /// Adds what a person found. Work that nobody checked is no evidence.
    pub fn checked(&mut self, kind: &K, correct: bool) {
        self.kinds
            .entry(kind.clone())
            .or_default()
            .add(&self.terms, correct);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TERMS: Terms = Terms {
        limit: 0.05,
        good: 0.01,
        doubt: 0.05,
        sample: 0.1,
    };

    /// Small and good enough for a test (SplitMix64).
    fn draw(state: &mut u64) -> f64 {
        *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    #[test]
    fn everything_starts_with_a_person() {
        let trust = Trust::new(TERMS);
        assert_eq!(trust.route(&"parts", 0.99), Route::Person);
    }

    #[test]
    fn the_permission_comes_after_enough_correct_results_and_only_for_that_kind() {
        let mut trust = Trust::new(TERMS);
        assert_eq!(TERMS.first_checks(), 73);
        for _ in 0..72 {
            trust.checked(&"parts", true);
        }
        assert!(!trust.may_act(&"parts"));
        trust.checked(&"parts", true);
        assert_eq!(trust.route(&"parts", 0.5), Route::Alone);
        assert_eq!(trust.route(&"parts", 0.05), Route::Sample);
        assert_eq!(trust.route(&"freight", 0.5), Route::Person);
    }

    #[test]
    fn one_mistake_takes_it_away_even_after_a_long_good_time() {
        let mut trust = Trust::new(TERMS);
        for _ in 0..10_000 {
            trust.checked(&"parts", true);
        }
        trust.checked(&"parts", false);
        assert!(!trust.may_act(&"parts"));
        let again = (0..)
            .take_while(|_| {
                let may = trust.may_act(&"parts");
                trust.checked(&"parts", true);
                !may
            })
            .count();
        assert_eq!(again, 40);
    }

    /// The promise in the module text, tried 4,000 times with 2,000 looks each.
    #[test]
    fn an_agent_at_the_limit_rarely_gets_the_permission() {
        let mut state = 7;
        let ever = (0..4_000).filter(|_| {
            let mut trust = Trust::new(TERMS);
            (0..2_000).any(|_| {
                trust.checked(&(), draw(&mut state) >= TERMS.limit);
                trust.may_act(&())
            })
        });
        let share = ever.count() as f64 / 4_000.0;
        assert!(share <= TERMS.doubt, "{share}");
        // And the bound is not far off, so it doesn't ask for much more evidence than needed.
        assert!(share > TERMS.doubt / 3.0, "{share}");
    }

    #[test]
    fn terms_that_make_no_sense_are_refused() {
        assert!(Terms::new(0.05, 0.01, 0.05, 0.1).is_some());
        assert!(Terms::new(0.01, 0.05, 0.05, 0.1).is_none());
        assert!(Terms::new(0.05, 0.0, 0.05, 0.1).is_none());
        assert!(Terms::new(0.05, 0.01, 0.05, 1.5).is_none());
    }
}
