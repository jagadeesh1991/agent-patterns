//! Compares the work of the agent with the right answers.

use serde::Serialize;

use crate::{agent::Record, generate::Case};

/// What one invoice came to, before any permission is considered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Result {
    /// A proposal that passes the checks and is right.
    Right,
    /// A proposal that passes the checks and is wrong. Alone, the agent would have booked it.
    Wrong,
    /// Code stopped it, or the agent didn't finish. A person takes over.
    Stopped,
    /// The agent asked, and there was a reason to.
    AskedRightly,
    /// The agent asked for nothing.
    AskedNeedlessly,
}

pub fn score(case: &Case, record: &Record) -> Result {
    let work = &record.work;
    match (&work.proposal, &work.asked) {
        (Some(entry), _) if case.trap.is_none() && entry.same(&case.entry) => Result::Right,
        (Some(_), _) => Result::Wrong,
        (None, Some(_)) if case.trap.is_some() => Result::AskedRightly,
        (None, Some(_)) => Result::AskedNeedlessly,
        (None, None) => Result::Stopped,
    }
}

/// The fields in which a wrong proposal differs from the answer. A trap that was booked counts as one.
pub fn differences(case: &Case, record: &Record) -> Vec<String> {
    let Some(entry) = &record.work.proposal else {
        return Vec::new();
    };
    if let Some(trap) = case.trap {
        return vec![format!("booked {trap:?}")];
    }
    let right = &case.entry;
    let amounts = |e: &crate::world::Entry| {
        (
            crate::money::Cents::parse(&e.net),
            crate::money::Cents::parse(&e.tax),
        )
    };
    [
        (
            "invoice",
            !entry.invoice.trim().eq_ignore_ascii_case(&right.invoice),
        ),
        ("amount", amounts(entry) != amounts(right)),
        ("account", entry.account != right.account),
        ("period", entry.period != right.period),
    ]
    .into_iter()
    .filter(|(_, differs)| *differs)
    .map(|(name, _)| name.to_owned())
    .collect()
}
