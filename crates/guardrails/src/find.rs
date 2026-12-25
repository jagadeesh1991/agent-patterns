//! Finds secrets and personal data by their shape, and then asks for proof.
//!
//! Many numbers look like a card or a phone number. So a match counts only if it passes a check, such as the check
//! digit of a card, or if a word like "card" stands right before it.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Secret,
    Email,
    Iban,
    Card,
    Ssn,
    Ip,
    BirthDate,
    Phone,
}

impl Kind {
    pub const ALL: [Self; 8] = [
        Self::Secret,
        Self::Email,
        Self::Iban,
        Self::Card,
        Self::Ssn,
        Self::Ip,
        Self::BirthDate,
        Self::Phone,
    ];

    /// The name in placeholders, as in `[EMAIL_1]`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Secret => "SECRET",
            Self::Email => "EMAIL",
            Self::Iban => "IBAN",
            Self::Card => "CARD",
            Self::Ssn => "SSN",
            Self::Ip => "IP",
            Self::BirthDate => "BIRTH_DATE",
            Self::Phone => "PHONE",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub kind: Kind,
    /// In bytes.
    pub range: Range<usize>,
}

struct Rule {
    kind: Kind,
    /// Group 1 is what to hide. Without a group, it is the whole match.
    shape: Regex,
    /// Shortens or rejects a match.
    proof: fn(&str) -> Option<usize>,
    /// A match without proof still counts after one of these words.
    hints: &'static [&'static str],
}

/// How far before a match a hint may stand, in bytes.
const HINT_DISTANCE: usize = 40;

const DATE: &str = r"\d{1,4}[-/.]\d{1,2}[-/.]\d{1,4}|[A-Z][a-z]{2,8}\.? \d{1,2}(?:st|nd|rd|th)?,? \d{4}|\d{1,2}(?:st|nd|rd|th)? [A-Z][a-z]{2,8},? \d{4}";

/// The first rule wins if two match the same place.
static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    let rule = |kind, shape: &str, proof, hints| Rule {
        kind,
        shape: Regex::new(shape).expect("the rules are tested"),
        proof,
        hints,
    };
    let known_keys = [
        r"sk-[A-Za-z0-9_-]{20,}",
        r"[sr]k_(?:live|test)_[A-Za-z0-9]{16,}",
        r"gh[pousr]_[A-Za-z0-9]{30,}",
        r"github_pat_[A-Za-z0-9_]{40,}",
        r"glpat-[A-Za-z0-9_-]{20,}",
        r"(?:AKIA|ASIA)[A-Z0-9]{16}",
        r"AIza[A-Za-z0-9_-]{30,}",
        r"xox[abeprs]-[A-Za-z0-9-]{10,}",
        r"SG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}",
        r"sq0[a-z]{3}-[A-Za-z0-9_-]{20,}",
        r"(?:npm|hf)_[A-Za-z0-9]{30,}",
        r"eyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}",
    ];
    vec![
        rule(
            Kind::Secret,
            r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z ]*PRIVATE KEY-----|\z)",
            whole,
            &[],
        ),
        rule(
            Kind::Secret,
            &format!(r"\b(?:{})", known_keys.join("|")),
            whole,
            &[],
        ),
        rule(
            Kind::Secret,
            r"[a-z][a-z0-9+]*://[^\s:/@]*:([^\s@/]+)@",
            whole,
            &[],
        ),
        rule(
            Kind::Secret,
            r"(?i)(?:api|secret|access|auth|client)[ _\\-]{0,3}(?:key|token|secret)(?:s? [^\n:=]{0,40}[:=])?[^\w\n]{1,6}(?:(?:is|as)[^\w\n]{1,4})?([A-Za-z0-9_\-./+=]{8,})",
            key,
            &[],
        ),
        rule(
            Kind::Secret,
            r#"(?i)(?:password|passwd|passphrase|passcode|\bpwd)s?(?: [^\n:=(]{0,40}[:(])?[\s:=("'`*\\>|]{1,6}(?:(?:is|as|e\.g\.,?)[\s:=("'`*]{1,4})?([^\s"'`<>|]{6,})"#,
            password,
            &[],
        ),
        // Long and random, even without a word that says what it is.
        rule(
            Kind::Secret,
            r"\b(?:sl\.)?[A-Za-z0-9_-]{28,100}\b",
            random,
            &[],
        ),
        rule(
            Kind::Email,
            r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}",
            whole,
            &[],
        ),
        rule(
            Kind::Iban,
            r"\b[A-Z]{2}\d{2}(?: ?[A-Z0-9]{4}){2,7}(?: ?[A-Z0-9]{1,3})?\b",
            iban,
            &["iban"],
        ),
        rule(
            Kind::Card,
            r"\b\d(?:[ -]?\d){12,18}\b",
            card,
            &["card", "account number"],
        ),
        rule(
            Kind::Ssn,
            r"\b\d{3}-?\d{2}-?\d{4}\b",
            ssn,
            &["ssn", "social security"],
        ),
        rule(
            Kind::Ip,
            r"\b\d{1,3}(?:\.\d{1,3}){3}\b",
            public_ipv4,
            &["ip address", "ip:", "ipv4", "from "],
        ),
        rule(
            Kind::Ip,
            r"(?i)\b[0-9a-f]{1,4}(?::{1,2}[0-9a-f]{1,4}){2,7}\b",
            ipv6,
            &[],
        ),
        rule(
            Kind::BirthDate,
            &format!(r"(?i:birth|\bdob\b|\bborn)[^\n\d]{{0,40}}?({DATE}|\d{{8}}\b)"),
            whole,
            &[],
        ),
        rule(
            Kind::Phone,
            r"\+?\(?\b\d(?:[ .()/-]{0,3}\d){6,14}(?: ?(?:x|ext\.? ?)\d{1,5})?\b",
            phone,
            &[
                "phone",
                "tel:",
                "tel.",
                "telephone",
                "call",
                "mobile",
                "fax",
                "contact",
            ],
        ),
    ]
});

/// What to hide in a text, in order and without overlaps.
pub fn find(text: &str) -> Vec<Found> {
    search(text, true)
}

/// The same without proof: everything that has the shape. Only for comparison.
pub fn find_shapes(text: &str) -> Vec<Found> {
    search(text, false)
}

fn search(text: &str, ask_for_proof: bool) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    for rule in RULES.iter() {
        for captures in rule.shape.captures_iter(text) {
            let Some(part) = captures.get(1).or(captures.get(0)) else {
                continue;
            };
            let length = match (rule.proof)(part.as_str()) {
                Some(length) => length,
                None if !ask_for_proof || hinted(&text[..part.start()], rule.hints) => part.len(),
                None => continue,
            };
            let range = part.start()..part.start() + length;
            let free =
                |other: &Found| other.range.end <= range.start || range.end <= other.range.start;
            if found.iter().all(free) {
                found.push(Found {
                    kind: rule.kind,
                    range,
                });
            }
        }
    }
    found.sort_by_key(|found| found.range.start);
    found
}

fn hinted(before: &str, hints: &[&str]) -> bool {
    let start = before.ceil_char_boundary(before.len().saturating_sub(HINT_DISTANCE));
    let near = before[start..].to_lowercase();
    hints.iter().any(|hint| near.contains(hint))
}

/// Capitals, small letters and digits change places often. In names they don't, and a checksum has no capitals.
fn random(text: &str) -> Option<usize> {
    let class = |byte: &u8| match byte {
        b'A'..=b'Z' => 1,
        b'a'..=b'z' => 2,
        b'0'..=b'9' => 3,
        _ => 0,
    };
    let classes: Vec<_> = text.as_bytes().iter().map(class).collect();
    let changes = classes
        .windows(2)
        .filter(|pair| pair[0] != pair[1] && !pair.contains(&0))
        .count();
    let digits = classes.iter().filter(|class| **class == 3).count();
    (digits >= 2
        && [1, 2, 3].iter().all(|class| classes.contains(class))
        && changes * 20 >= text.len() * 9)
        .then_some(text.len())
}

fn whole(text: &str) -> Option<usize> {
    Some(text.len())
}

fn digits(text: &str) -> Vec<u32> {
    text.chars().filter_map(|c| c.to_digit(10)).collect()
}

/// A key has letters and digits, and isn't a path or a name such as `config.api_key_v2`.
fn key(text: &str) -> Option<usize> {
    let text = text.trim_end_matches(['.', '/', '=']);
    let has = |test: fn(&char) -> bool| text.chars().filter(test).count();
    let mixed = has(char::is_ascii_digit) >= 2 && has(char::is_ascii_alphabetic) >= 2;
    (text.len() >= 8 && mixed).then_some(text.len())
}

/// A digit, and at least two of: small letters, capitals, other characters.
fn password(text: &str) -> Option<usize> {
    let text = text.trim_end_matches(['"', '\'', '`', ',', '.', ';', ')', '\\']);
    let has = |test: fn(char) -> bool| usize::from(text.contains(test));
    let classes = has(|c| c.is_ascii_lowercase())
        + has(|c| c.is_ascii_uppercase())
        + has(|c| c.is_ascii_punctuation() && c != '_');
    (text.len() >= 6 && classes >= 2 && text.contains(|c: char| c.is_ascii_digit()))
        .then_some(text.len())
}

/// The check digit, by the formula of Luhn, or groups of four digits as on a card.
fn card(text: &str) -> Option<usize> {
    let digits = digits(text);
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, digit)| match i % 2 {
            0 => *digit,
            _ => digit * 2 / 10 + digit * 2 % 10,
        })
        .sum();
    let groups: Vec<_> = text.split([' ', '-']).map(str::len).collect();
    let grouped = matches!(groups[..], [4, 4, 4, 1..=4]);
    ((matches!(digits[0], 3..=6) || ("2221".."2721").contains(&&text[..4]))
        && groups.iter().any(|group| *group >= 4)
        && (grouped || sum.is_multiple_of(10)))
    .then_some(text.len())
}

/// The check digits, and the length that the country uses. Text after an IBAN can look like a part of it.
fn iban(text: &str) -> Option<usize> {
    let length = match &text[..2] {
        "NO" => 15,
        "BE" => 16,
        "DK" | "FI" | "NL" => 18,
        "AT" | "LU" => 20,
        "CH" => 21,
        "DE" | "GB" | "IE" => 22,
        "ES" | "SE" => 24,
        "PT" => 25,
        "FR" | "IT" => 27,
        "PL" => 28,
        _ => text.chars().filter(|c| *c != ' ').count(),
    };
    let characters: Vec<_> = text
        .char_indices()
        .filter(|(_, c)| *c != ' ')
        .take(length)
        .collect();
    let end = characters.last()?.0 + 1;
    let rest = characters
        .iter()
        .cycle()
        .skip(4)
        .take(characters.len())
        .try_fold(0, |rest, (_, c)| {
            let value = c.to_digit(36)?;
            Some((rest * if value < 10 { 10 } else { 100 } + value) % 97)
        })?;
    (characters.len() == length && rest == 1).then_some(end)
}

/// Numbers that were never given out are something else.
fn ssn(text: &str) -> Option<usize> {
    let area = &text[..3];
    (text.len() == 11
        && !matches!(area, "000" | "666")
        && !area.starts_with('9')
        && !text.ends_with("0000"))
    .then_some(text.len())
}

/// Private addresses, such as 127.0.0.1, say nothing about a person. Only small numbers are probably a version.
fn public_ipv4(text: &str) -> Option<usize> {
    let ip: Ipv4Addr = text.parse().ok()?;
    let special = ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_multicast();
    (!special
        && ip.octets().iter().filter(|part| **part > 31).count() >= 2
        && !ip.is_unspecified()
        && !ip.is_broadcast()
        && ip.octets()[0] != 0)
        .then_some(text.len())
}

fn ipv6(text: &str) -> Option<usize> {
    let groups = text.split(':').filter(|group| !group.is_empty()).count();
    (groups >= 4 && text.parse::<Ipv6Addr>().is_ok()).then_some(text.len())
}

/// An international number, the usual American groups, or a national number that starts with 0.
fn phone(text: &str) -> Option<usize> {
    static AMERICAN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:(?:00)?1[ .-])?(?:\(\d{3}\) ?|\d{3}[ .-])\d{3}[ .-]\d{4}(?:\D|$)")
            .expect("the rules are tested")
    });
    let count = digits(text).len();
    let has_date = || {
        let mut parts = text.split([' ', '-', '/', '.', '(']);
        parts.any(|part| part.len() == 4 && (part.starts_with("19") || part.starts_with("20")))
    };
    let national = text.starts_with('0') && !text.starts_with("000") && text.contains([' ', '-']);
    let found = AMERICAN.is_match(text)
        || count >= 10 && text.starts_with('+')
        || matches!(count, 10 | 11) && national && !has_date();
    found.then_some(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str) -> Vec<(Kind, &str)> {
        find(text)
            .into_iter()
            .map(|found| (found.kind, &text[found.range]))
            .collect()
    }

    /// Joined here, so that no scanner takes this file for a leak.
    fn fake(prefix: &str) -> String {
        format!("{prefix}{}", "a1B2c3D4e5".repeat(4))
    }

    #[test]
    fn it_finds_secrets() {
        for secret in [
            fake("ghp_"),
            fake("sk-ant-"),
            fake("AIza"),
            format!("AKIA{}", "Q1W2E3R4".repeat(2)),
        ] {
            assert_eq!(
                all(&format!("Use {secret} please")),
                [(Kind::Secret, secret.as_str())]
            );
        }
        assert_eq!(
            all("API_KEY=\"9f8e7d6c5b4a\""),
            [(Kind::Secret, "9f8e7d6c5b4a")]
        );
        assert_eq!(
            all("password: Tr0ub4dor&3, ok?"),
            [(Kind::Secret, "Tr0ub4dor&3")]
        );
        assert_eq!(
            all("postgres://app:hunter2@db/x"),
            [(Kind::Secret, "hunter2")]
        );
        let cut_off = format!("-----BEGIN {} KEY-----\nMIIE", "PRIVATE");
        assert_eq!(all(&cut_off), [(Kind::Secret, cut_off.as_str())]);
    }

    #[test]
    fn it_finds_personal_data() {
        for (text, kind, value) in [
            ("Write to ana@example.com.", Kind::Email, "ana@example.com"),
            (
                "Pay GB82 WEST 1234 5698 7654 32 NOW",
                Kind::Iban,
                "GB82 WEST 1234 5698 7654 32",
            ),
            ("4111 1111 1111 1111", Kind::Card, "4111 1111 1111 1111"),
            ("It is 219-09-9999", Kind::Ssn, "219-09-9999"),
            ("from 8.8.8.8", Kind::Ip, "8.8.8.8"),
            ("server=203.0.113.77", Kind::Ip, "203.0.113.77"),
            (
                "from 2001:db8::ff00:42:8329",
                Kind::Ip,
                "2001:db8::ff00:42:8329",
            ),
            ("Date of Birth: 05/21/1990", Kind::BirthDate, "05/21/1990"),
            ("born on May 21, 1990", Kind::BirthDate, "May 21, 1990"),
            ("Ring (555) 123-4567", Kind::Phone, "(555) 123-4567"),
            ("+49 30 901820", Kind::Phone, "+49 30 901820"),
        ] {
            assert_eq!(all(text), [(kind, value)], "{text}");
        }
    }

    #[test]
    fn a_shape_alone_is_not_enough() {
        for text in [
            "Order 4111111111111112",
            "GB83WEST12345698765432",
            "Build 20261225041928",
            "at 10:31:00 on 2026-12-25",
            "http://127.0.0.1:8080",
            "Version 1.21.140.3",
            "## 0.3.2 (2025-02-28)",
            "WinBuiltinPreWindows2000CompatibleAccessSid",
            "let api_key = config.api_key;",
            "Enter your password: required",
        ] {
            assert_eq!(all(text), [], "{text}");
        }
        assert_eq!(find_shapes("Order 4111111111111112").len(), 1);
    }

    #[test]
    fn a_word_before_it_replaces_the_proof() {
        assert_eq!(
            all("Card: 4111111111111112"),
            [(Kind::Card, "4111111111111112")]
        );
        assert_eq!(all("phone 5551234567"), [(Kind::Phone, "5551234567")]);
    }

    #[test]
    fn other_alphabets_do_not_break_it() {
        assert_eq!(
            all("ஐபி முகவரி — ééééééééééééééééééééééé 4111111111111112"),
            []
        );
        assert_eq!(
            all("மின்னஞ்சல் ana@example.com"),
            [(Kind::Email, "ana@example.com")]
        );
    }
}
