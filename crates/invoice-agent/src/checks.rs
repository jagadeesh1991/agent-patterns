//! What code can check without understanding the invoice.
//!
//! Some findings go back to the agent, which may have misread something. The others go to a person, because a second try
//! can't make them right.

use crate::{
    money::Cents,
    world::{Entry, Order, PEOPLE, Records},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    /// The agent can correct it.
    Fix(String),
    /// Only a person can decide.
    Stop(&'static str),
}

/// The words of a text without the marks around them.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split_whitespace()
        .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
}

pub fn has_amount(text: &str, amount: Cents) -> bool {
    words(text).any(|word| word.contains(['.', ',']) && Cents::parse(word) == Some(amount))
}

/// Bank accounts in a text: two letters and 14 to 30 digits or letters, with or without spaces.
fn ibans(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in text.lines() {
        let words: Vec<_> = words(line).collect();
        for (i, first) in words.iter().enumerate() {
            let head = first.as_bytes();
            if head.len() < 4
                || !head[..2].iter().all(u8::is_ascii_uppercase)
                || !head[2..4].iter().all(u8::is_ascii_digit)
            {
                continue;
            }
            let mut iban = String::new();
            for word in &words[i..] {
                let part = word
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b.is_ascii_uppercase());
                if !part || !(iban.is_empty() || word.len() <= 4) {
                    break;
                }
                iban += word;
            }
            if (16..=34).contains(&iban.len()) {
                found.push(iban);
            }
        }
    }
    found
}

/// The order that the document names, and the cost center by rule R8. No model is needed to find a known number or name in
/// a text.
pub fn order_and_center<'a>(
    records: &'a Records,
    supplier: &str,
    text: &str,
) -> Option<(Option<&'a Order>, u16)> {
    let ours =
        |order: &&Order| order.supplier == supplier && words(text).any(|word| word == order.number);
    let orders: Vec<_> = records.orders.iter().filter(ours).collect();
    let people: Vec<_> = PEOPLE
        .iter()
        .filter(|(name, _)| text.contains(name))
        .collect();
    match (&orders[..], &people[..]) {
        ([order], _) => Some((Some(order), order.cost_center)),
        ([], [(_, center)]) => Some((None, *center)),
        // Nobody, or more than one.
        _ => None,
    }
}

/// Checks a booking against the records and the document.
pub fn check(records: &Records, supplier: &str, text: &str, entry: &Entry) -> Vec<Finding> {
    use Finding::{Fix, Stop};
    let Some(supplier) = records.supplier(supplier) else {
        return vec![Stop("unknown supplier")];
    };
    let mut findings = Vec::new();
    let number = entry.invoice.trim();
    if number.is_empty()
        || Cents::parse(number).is_some_and(|amount| has_amount(text, amount))
        || !words(text).any(|word| word.eq_ignore_ascii_case(number))
    {
        findings.push(Fix(format!("{number:?} isn't the invoice number")));
    }
    if records
        .booked
        .iter()
        .any(|(s, n)| *s == supplier.id && n.eq_ignore_ascii_case(number))
    {
        findings.push(Stop("already booked"));
    }
    if ibans(text).iter().any(|iban| *iban != supplier.iban) {
        findings.push(Stop("another bank account"));
    }

    let amounts = (Cents::parse(&entry.net), Cents::parse(&entry.tax));
    match amounts {
        (Some(net), Some(tax)) if net.0 > 0 => {
            for (name, amount) in [("net", net), ("tax", tax)] {
                if !has_amount(text, amount) {
                    findings.push(Fix(format!(
                        "The {name} amount {amount} isn't in the document"
                    )));
                }
            }
            let total = Cents(net.0.saturating_add(tax.0));
            if !has_amount(text, total) {
                findings.push(Fix(format!(
                    "Net and tax add up to {total}, which isn't in the document"
                )));
            }
        }
        _ => findings.push(Fix("net and tax must be amounts such as 1234.50".into())),
    }
    if let Some(order) = entry
        .order
        .as_deref()
        .and_then(|number| records.order(number))
    {
        // Two percent more is normal: weights and lengths differ a little.
        if amounts.0.is_some_and(|net| net.0 * 100 > order.net.0 * 102) {
            findings.push(Stop("more than the order"));
        }
    }
    if !supplier.kind.accounts().contains(&entry.account) {
        findings.push(Fix(format!(
            "Account {} is never used for {}",
            entry.account,
            supplier.kind.name()
        )));
    }
    let month = entry.period.split_once('-').and_then(|(year, month)| {
        let digits = |s: &str, n| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
        (digits(year, 4) && digits(month, 2)).then(|| month.parse::<u32>().ok())?
    });
    if !month.is_some_and(|month| (1..=12).contains(&month)) {
        findings.push(Fix("The date must look like 2026-03-31".into()));
    }
    findings
}
