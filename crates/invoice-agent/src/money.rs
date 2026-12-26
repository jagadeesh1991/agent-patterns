//! Amounts as whole cents. There is no floating point number in here.

use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cents(pub i64);

impl fmt::Display for Cents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        write!(f, "{sign}{}.{:02}", self.0.abs() / 100, self.0.abs() % 100)
    }
}

impl Cents {
    /// Reads `1234.5`, `1,234.50` and `1.234,50`, also with `EUR`. The last mark with one or two digits after it separates the cents.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text
            .strip_suffix("EUR")
            .or(text.strip_suffix("eur"))
            .unwrap_or(text)
            .trim();
        let (whole, cents) = match text.rfind(['.', ',']) {
            Some(at) if (1..=2).contains(&(text.len() - at - 1)) => (&text[..at], &text[at + 1..]),
            _ => (text, ""),
        };
        let whole: String = whole
            .chars()
            .filter(|c| !matches!(c, '.' | ',' | ' ' | '\''))
            .collect();
        let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        if whole.is_empty() || whole.len() > 12 || !digits(&whole) || !digits(cents) {
            return None;
        }
        Some(Self(format!("{whole}{cents:0<2}").parse().ok()?))
    }

    /// With a comma for thousands: `1,234.50`.
    pub fn grouped(self) -> String {
        let text = self.to_string();
        let (whole, cents) = text.split_once('.').expect("always has cents");
        let mut out = String::new();
        for (i, digit) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i).is_multiple_of(3) {
                out.push(',');
            }
            out.push(digit);
        }
        format!("{out}.{cents}")
    }

    /// The way much of Europe writes it: `1.234,50`.
    pub fn european(self) -> String {
        let swap = |c| match c {
            ',' => '.',
            '.' => ',',
            c => c,
        };
        self.grouped().chars().map(swap).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_to_write_an_amount_is_read_back() {
        for cents in [0, 5, 50, 99_999, 100_000, 123_450, 123_456_789] {
            let amount = Cents(cents);
            for text in [amount.to_string(), amount.grouped(), amount.european()] {
                assert_eq!(Cents::parse(&text), Some(amount), "{text}");
            }
        }
        assert_eq!(Cents::parse("1,234"), Some(Cents(123_400)));
        assert_eq!(Cents::parse("12.5"), Some(Cents(1_250)));
        assert_eq!(Cents::parse("1.689,00 EUR"), Some(Cents(168_900)));
        for bad in ["", "abc", "-5", "1.2e3", ".", "99999999999999999999"] {
            assert_eq!(Cents::parse(bad), None, "{bad}");
        }
    }
}
