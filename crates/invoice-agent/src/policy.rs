//! Which bookings may take effect without a person? Compares answers to that question on the same recorded work.
//!
//! The agent has worked on each invoice once. What it proposed doesn't depend on who approves it, so every policy can be
//! tried on the same proposals, in many orders, without a model.

use earned_trust::{Route, Terms, Trust};

use crate::{generate::Rng, score::Result, world::Kind};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Policy {
    /// A person approves every booking.
    Person,
    /// Every booking that passes the checks takes effect.
    Alone,
    /// The usual pilot: a person checks the first ones of each kind. If all are right, the agent is trusted for good.
    Pilot(u32),
    /// Earned permission, with one account of evidence for all kinds together.
    EarnedOnce(Terms),
    /// Earned permission for each kind.
    Earned(Terms),
}

/// One invoice in the stream.
pub type Item = (Kind, Result);

/// What a policy led to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub invoices: u32,
    /// Invoices that a person had to look at, before or after the booking.
    pub looked_at: u32,
    /// Wrong entries that took effect and that nobody noticed.
    pub wrong: u32,
    /// Wrong entries that took effect and were found in a sample.
    pub found_later: u32,
}

/// Runs a stream of invoices through a policy. `overlooks` is the share of mistakes that the person doesn't notice.
pub fn follow(
    policy: Policy,
    overlooks: f64,
    stream: impl IntoIterator<Item = Item>,
    rng: &mut Rng,
) -> Tally {
    let mut tally = Tally::default();
    let mut trust = match policy {
        Policy::Earned(terms) | Policy::EarnedOnce(terms) => Some(Trust::new(terms)),
        _ => None,
    };
    let mut pilots = [(0, true); Kind::ALL.len()];
    for (kind, result) in stream {
        tally.invoices += 1;
        let right = match result {
            Result::Right => true,
            Result::Wrong => false,
            // It never became a booking. A person takes over under every policy.
            Result::Stopped | Result::AskedRightly | Result::AskedNeedlessly => {
                tally.looked_at += 1;
                continue;
            }
        };
        let key = if matches!(policy, Policy::EarnedOnce(_)) {
            Kind::Parts
        } else {
            kind
        };
        let pilot = &mut pilots[kind as usize];
        let route = match (policy, &trust) {
            (Policy::Person, _) => Route::Person,
            (Policy::Alone, _) => Route::Alone,
            (Policy::Pilot(first), _) if pilot.0 < first || !pilot.1 => Route::Person,
            (_, Some(trust)) => trust.route(&key, rng.share()),
            (_, None) => Route::Alone,
        };
        if route == Route::Alone {
            tally.wrong += u32::from(!right);
            continue;
        }
        tally.looked_at += 1;
        let noticed = !right && rng.share() >= overlooks;
        if !right {
            match (noticed, route) {
                (false, _) => tally.wrong += 1,
                (true, Route::Sample) => tally.found_later += 1,
                (true, _) => {}
            }
        }
        // The person's opinion counts as evidence, also when it is wrong.
        pilot.0 += 1;
        pilot.1 &= !noticed;
        if let Some(trust) = &mut trust {
            trust.checked(&key, !noticed);
        }
    }
    tally
}

/// Draws `length` invoices from the recorded ones, with repetition and all kinds equally often.
pub fn stream<'a>(recorded: &'a [Vec<Result>], length: usize, rng: &mut Rng) -> Vec<Item> {
    let kinds: Vec<_> = Kind::ALL
        .into_iter()
        .filter(|kind| !recorded[*kind as usize].is_empty())
        .collect();
    (0..length)
        .map(|_| {
            let kind = kinds[rng.below(kinds.len())];
            let of: &'a [Result] = &recorded[kind as usize];
            (kind, of[rng.below(of.len())])
        })
        .collect()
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

    fn work(right: usize, wrong: usize) -> Vec<Item> {
        // The mistakes come last.
        let mut items = vec![(Kind::Parts, Result::Right); right];
        items.extend(vec![(Kind::Parts, Result::Wrong); wrong]);
        items
    }

    fn tally(policy: Policy, items: Vec<Item>) -> Tally {
        follow(policy, 0.0, items, &mut Rng(1))
    }

    #[test]
    fn a_careful_person_sees_everything_and_lets_nothing_through() {
        let t = tally(Policy::Person, work(90, 10));
        assert_eq!((t.looked_at, t.wrong), (100, 0));
    }

    #[test]
    fn an_agent_alone_books_its_mistakes() {
        let t = tally(Policy::Alone, work(90, 10));
        assert_eq!((t.looked_at, t.wrong), (0, 10));
    }

    #[test]
    fn a_pilot_never_notices_that_the_agent_got_worse() {
        assert_eq!(tally(Policy::Pilot(20), work(400, 300)).wrong, 300);
        let earned = tally(Policy::Earned(TERMS), work(400, 300));
        // About one in ten is checked, and the first find ends it.
        assert!(earned.wrong < 40 && earned.found_later == 1, "{earned:?}");
    }

    #[test]
    fn work_that_was_stopped_always_goes_to_a_person() {
        for policy in [Policy::Alone, Policy::Earned(TERMS)] {
            let items = vec![
                (Kind::Parts, Result::Stopped),
                (Kind::Freight, Result::AskedNeedlessly),
            ];
            assert_eq!(tally(policy, items).looked_at, 2);
        }
    }

    #[test]
    fn a_person_who_overlooks_mistakes_lets_them_through() {
        let t = follow(Policy::Person, 0.5, work(0, 1_000), &mut Rng(3));
        assert!((400..600).contains(&t.wrong), "{t:?}");
    }
}
