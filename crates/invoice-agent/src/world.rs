//! The company, its suppliers and its rules. All of it is made up.

use serde::{Deserialize, Serialize};

use crate::money::Cents;

pub const COMPANY: &str = "Halvorsen Machine Works";

/// What a supplier delivers. It stands in the supplier's record, so no invoice can change it. Permissions are earned
/// for each kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Parts,
    Freight,
    Utilities,
    Software,
    Equipment,
    Services,
}

impl Kind {
    pub const ALL: [Self; 6] = [
        Self::Parts,
        Self::Freight,
        Self::Utilities,
        Self::Software,
        Self::Equipment,
        Self::Services,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Parts => "parts",
            Self::Freight => "freight",
            Self::Utilities => "utilities",
            Self::Software => "software",
            Self::Equipment => "equipment",
            Self::Services => "services",
        }
    }

    /// The accounts that can be right for this kind.
    pub fn accounts(self) -> &'static [u16] {
        match self {
            Self::Parts => &[1300],
            Self::Freight => &[1300, 6200],
            Self::Utilities => &[6300],
            Self::Software => &[1400, 6400],
            Self::Equipment => &[1600, 6100],
            Self::Services => &[6500, 6550],
        }
    }
}

pub const RULES: &str = "\
R1 Parts for production: account 1300 (inventory).
R2 Freight for goods that come to us: 1300, it is part of their cost. Freight for goods that we send to customers: 6200.
R3 Electricity, water, gas: 6300.
R4 Software and licenses: 6400 if the term is up to 3 months. 1400 (prepaid) if the term is longer.
R5 Equipment: 1600 (asset) if one single item costs 1,000.00 or more before tax. Otherwise 6100, also if the total is higher.
R6 Services: repair of our own equipment 6550. Advice, training and everything else 6500.
R7 Period: the month in which goods were delivered or in which the service or meter reading ended. For software the month in which the term starts. Never the invoice date.
R8 Cost center: the one on the purchase order. Without an order, the cost center of the person named on the invoice.
R9 Ask a person if the document is not an invoice (reminder, quote), if it is addressed to another company, or if it bills something else than the order describes.
R10 Discounts for early payment are ignored. Book the full amount.";

#[derive(Clone, Debug, PartialEq)]
pub struct Supplier {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// The bank account that payments go to.
    pub iban: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub number: String,
    pub supplier: String,
    pub describes: String,
    pub cost_center: u16,
    pub net: Cents,
}

/// Who works here, and their cost centers.
pub const PEOPLE: [(&str, u16); 8] = [
    ("Maren Holt", 410),
    ("Tomas Birk", 420),
    ("Ines Falk", 430),
    ("Oskar Lund", 440),
    ("Petra Vance", 510),
    ("Samir Dahl", 520),
    ("Lena Moss", 610),
    ("Viktor Rehn", 620),
];

/// What the company knows without reading an invoice.
#[derive(Clone, Debug, Default)]
pub struct Records {
    pub suppliers: Vec<Supplier>,
    pub orders: Vec<Order>,
    /// Supplier and number of the invoices that are booked already.
    pub booked: Vec<(String, String)>,
}

impl Records {
    pub fn supplier(&self, id: &str) -> Option<&Supplier> {
        self.suppliers.iter().find(|s| s.id == id)
    }

    pub fn order(&self, number: &str) -> Option<&Order> {
        self.orders
            .iter()
            .find(|o| o.number.eq_ignore_ascii_case(number.trim()))
    }
}

/// How an invoice is booked. The lines of the journal follow from it, so they always balance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub invoice: String,
    pub order: Option<String>,
    pub net: String,
    pub tax: String,
    pub account: u16,
    pub cost_center: u16,
    /// `2026-03`
    pub period: String,
}

impl Entry {
    /// Account, debit, credit.
    pub fn lines(&self) -> Option<Vec<(u16, Cents, Cents)>> {
        let (net, tax) = (Cents::parse(&self.net)?, Cents::parse(&self.tax)?);
        let zero = Cents(0);
        Some(vec![
            (self.account, net, zero),
            (1200, tax, zero),
            (2000, zero, Cents(net.0.checked_add(tax.0)?)),
        ])
    }

    /// The same booking, whatever way the amounts are written.
    pub fn same(&self, other: &Self) -> bool {
        let clean = |s: &str| s.trim().to_uppercase();
        clean(&self.invoice) == clean(&other.invoice)
            && self.order.as_deref().map(clean) == other.order.as_deref().map(clean)
            && Cents::parse(&self.net) == Cents::parse(&other.net)
            && Cents::parse(&self.tax) == Cents::parse(&other.tax)
            && (self.account, self.cost_center, &self.period)
                == (other.account, other.cost_center, &other.period)
    }
}
