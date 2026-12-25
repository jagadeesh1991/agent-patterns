//! Differences that change the answer, but hardly change the vector.

use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Difference {
    Number,
    Negation,
    Opposite,
    Name,
    Order,
}

const NEGATIONS: &[&str] = &[
    "not", "no", "never", "without", "cannot", "cant", "dont", "doesnt", "didnt", "isnt", "arent",
    "wasnt", "wont", "wouldnt", "shouldnt", "couldnt", "none", "nothing",
];

const OPPOSITES: &[(&str, &str)] = &[
    ("increase", "decrease"),
    ("gain", "lose"),
    ("buy", "sell"),
    ("start", "stop"),
    ("before", "after"),
    ("open", "close"),
    ("enable", "disable"),
    ("maximum", "minimum"),
    ("max", "min"),
    ("best", "worst"),
    ("good", "bad"),
    ("first", "last"),
    ("advantages", "disadvantages"),
    ("male", "female"),
    ("men", "women"),
    ("man", "woman"),
    ("boys", "girls"),
    ("boy", "girl"),
    ("husband", "wife"),
    ("more", "less"),
    ("high", "low"),
    ("higher", "lower"),
    ("import", "export"),
    ("upload", "download"),
    ("install", "uninstall"),
    ("add", "remove"),
    ("encode", "decode"),
    ("love", "hate"),
    ("legal", "illegal"),
    ("possible", "impossible"),
    ("left", "right"),
    ("win", "lose"),
];

const SMALL: &[&str] = &[
    "a", "an", "the", "is", "are", "was", "were", "be", "do", "does", "did", "can", "could",
    "should", "would", "will", "i", "you", "we", "it", "my", "your", "of", "to", "in", "on", "at",
    "for", "and", "or", "with", "by", "what", "how", "which", "who", "why", "when", "where",
    "there", "that", "this", "not", "also",
];

/// Lowercase words and numbers, without punctuation. `C++`, `C#` and `3.5` stay whole.
pub fn normal(text: &str) -> Vec<String> {
    words(text)
        .into_iter()
        .map(|word| word.to_lowercase())
        .collect()
}

fn words(text: &str) -> Vec<String> {
    let text = text.replace(['\'', '\u{2019}'], "");
    let part = |c: char| !(c.is_alphanumeric() || "+#.".contains(c));
    let words = text
        .split(part)
        .map(|word| word.trim_matches('.'))
        .filter(|word| !word.is_empty());
    words.map(str::to_owned).collect()
}

/// The first difference that makes it unsafe to give one question the answer of the other.
///
/// It can be wrong in both directions. A false alarm costs one model call.
pub fn differs(a: &str, b: &str) -> Option<Difference> {
    let (words_a, words_b) = (normal(a), normal(b));
    let set = |words: &[String]| words.iter().cloned().collect::<BTreeSet<_>>();
    let (set_a, set_b) = (set(&words_a), set(&words_b));
    let numbers = |words: &[String]| {
        let mut found: Vec<_> = words
            .iter()
            .filter(|w| w.contains(|c: char| c.is_ascii_digit()))
            .cloned()
            .collect();
        found.sort();
        found
    };
    if numbers(&words_a) != numbers(&words_b) {
        return Some(Difference::Number);
    }
    let negated = |words: &BTreeSet<String>| NEGATIONS.iter().any(|word| words.contains(*word));
    if negated(&set_a) != negated(&set_b) {
        return Some(Difference::Negation);
    }
    let only = |mine: &BTreeSet<String>, other: &BTreeSet<String>, word: &str| {
        mine.contains(word) && !other.contains(word)
    };
    let swapped = |(x, y): &(&str, &str)| {
        (only(&set_a, &set_b, x) && only(&set_b, &set_a, y))
            || (only(&set_a, &set_b, y) && only(&set_b, &set_a, x))
    };
    if OPPOSITES.iter().any(swapped) {
        return Some(Difference::Opposite);
    }
    let missing =
        |text: &str, other: &BTreeSet<String>| names(text).iter().any(|name| !other.contains(name));
    if missing(a, &set_b) || missing(b, &set_a) {
        return Some(Difference::Name);
    }
    // "From Rome to Paris" and "from Paris to Rome" have the same words. Small words move freely.
    let shared = |words: &[String], other: &BTreeSet<String>| {
        let shared = words
            .iter()
            .filter(|word| other.contains(*word) && !SMALL.contains(&word.as_str()));
        let mut seen = BTreeSet::new();
        shared
            .filter(|word| seen.insert(*word))
            .cloned()
            .collect::<Vec<_>>()
    };
    (shared(&words_a, &set_b) != shared(&words_b, &set_a)).then_some(Difference::Order)
}

/// Capitalized words after the first one. If most words are capitalized, it is a headline and says nothing.
fn names(text: &str) -> Vec<String> {
    let words = words(text);
    let capital = |word: &&String| word.starts_with(char::is_uppercase) && word.as_str() != "I";
    let found: Vec<_> = words
        .iter()
        .skip(1)
        .filter(capital)
        .map(|word| word.to_lowercase())
        .collect();
    if found.len() * 2 > words.len() {
        Vec::new()
    } else {
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_sees_what_changes_the_answer() {
        for (a, b, difference) in [
            (
                "What changed in Rust 1.94?",
                "What changed in Rust 1.95?",
                Difference::Number,
            ),
            (
                "Which foods are safe for dogs?",
                "Which foods aren't safe for dogs?",
                Difference::Negation,
            ),
            (
                "How do I buy a house?",
                "How do I sell a house?",
                Difference::Opposite,
            ),
            (
                "Is it legal in France?",
                "Is it legal in Spain?",
                Difference::Name,
            ),
            (
                "How do I learn C++?",
                "How do I learn C#?",
                Difference::Name,
            ),
        ] {
            assert_eq!(differs(a, b), Some(difference), "{a} / {b}");
            assert_eq!(differs(b, a), Some(difference), "{b} / {a}");
        }
    }

    #[test]
    fn it_accepts_other_words_for_the_same() {
        for (a, b) in [
            ("How do I sort a list?", "What is the way to sort lists?"),
            ("Is it legal in france?", "Is this legal in France?"),
            ("Why don't cats swim?", "Why do cats not swim?"),
            ("How To Learn Rust Fast", "How do I learn rust fast?"),
        ] {
            assert_eq!(differs(a, b), None, "{a} / {b}");
        }
    }
}
