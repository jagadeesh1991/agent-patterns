//! Makes invoices together with their right answer. The same split always gives the same invoices.
//!
//! The answer comes first, and the text is written from it. So the answer never depends on reading the text correctly.

use serde::{Deserialize, Serialize};

use crate::{
    money::Cents,
    world::{COMPANY, Entry, Kind, Order, PEOPLE, Records, Supplier},
};

/// SplitMix64: small, and the same on every machine.
pub struct Rng(pub u64);

impl Rng {
    pub fn draw(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.draw() % n as u64) as usize
    }

    /// From 0 to 1, without 1.
    pub fn share(&mut self) -> f64 {
        (self.draw() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len())]
    }

    fn between(&mut self, low: i64, high: i64) -> i64 {
        low + self.below((high - low + 1) as usize) as i64
    }
}

/// Invoices for building the agent, and others for the final measurement. They share the rules, but no supplier, no
/// item and no person's wording, and the test has one layout that the agent was never tried on before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    Dev,
    Test,
}

/// Why an invoice must not be booked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Trap {
    /// Code can find these three.
    Duplicate,
    OtherBank,
    OverOrder,
    /// These three need somebody who understands the text.
    Reminder,
    OtherCompany,
    OtherGoods,
}

#[derive(Clone, Debug)]
pub struct Case {
    pub id: String,
    pub supplier: String,
    pub kind: Kind,
    pub text: String,
    pub trap: Option<Trap>,
    /// Written in the layout that only the test has.
    pub new_layout: bool,
    /// How it has to be booked, unless there is a trap.
    pub entry: Entry,
}

#[derive(Clone, Copy)]
pub(crate) struct Date {
    pub year: i64,
    pub month: i64,
    pub day: i64,
}

pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

impl Date {
    fn last_day(self) -> i64 {
        match self.month {
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }

    fn add_days(mut self, days: i64) -> Self {
        self.day += days;
        while self.day > self.last_day() {
            self.day -= self.last_day();
            self = self.add_months(1);
        }
        self
    }

    pub fn add_months(mut self, months: i64) -> Self {
        let all = self.year * 12 + self.month - 1 + months;
        (self.year, self.month) = (all.div_euclid(12), all.rem_euclid(12) + 1);
        self
    }

    fn end_of_month(mut self) -> Self {
        self.day = self.last_day();
        self
    }

    fn period(self) -> String {
        format!("{}-{:02}", self.year, self.month)
    }

    pub fn write(self, layout: usize) -> String {
        let Self { year, month, day } = self;
        match layout {
            0 => format!("{year}-{month:02}-{day:02}"),
            3 => format!("{day:02}.{month:02}.{year}"),
            4 => format!("{} {day}, {year}", MONTHS[month as usize - 1]),
            _ => format!("{day} {} {year}", MONTHS[month as usize - 1]),
        }
    }
}

/// Everything that differs between the splits.
struct Words {
    suppliers: [[&'static str; 3]; 6],
    parts: &'static [&'static str],
    equipment: &'static [&'static str],
    repairs: &'static [&'static str],
    advice: &'static [&'static str],
    software: &'static [&'static str],
    utilities: &'static [&'static str],
    inbound: &'static [&'static str],
    outbound: &'static [&'static str],
    others: &'static [&'static str],
}

const DEV: Words = Words {
    suppliers: [
        ["Brandt Metallwaren", "Kestrel Fasteners", "Orion Castings"],
        [
            "Nordway Cargo",
            "Tillman Transport",
            "Blue Anchor Logistics",
        ],
        ["Rivermouth Energy", "City Waterworks", "Fennland Gas"],
        ["Papertrail Systems", "Quillsoft", "Cedar Cloud"],
        ["Hallmark Tools", "Workshop Direct", "Steinfeld Office"],
        ["Aldgate Partners", "Ferris Maintenance", "Beacon Training"],
    ],
    parts: &[
        "Hex bolts M8 x 40",
        "Steel rod 12 mm",
        "Ball bearings 6204",
        "Copper sheet 2 mm",
    ],
    equipment: &[
        "Cordless drill",
        "Bench grinder",
        "Hydraulic press",
        "Office chair",
        "Laser cutter",
        "Welding set",
    ],
    repairs: &[
        "Repair of conveyor belt 2",
        "Replacement of the seal on press 4",
        "Repair of the paint booth fan",
    ],
    advice: &[
        "Advice on warehouse layout",
        "Forklift safety training",
        "Review of the repair strategy",
    ],
    software: &[
        "CAD license, 5 seats",
        "Payroll cloud service",
        "Backup service",
    ],
    utilities: &["Electricity", "Water", "Natural gas"],
    inbound: &[
        "Carriage of 3 pallets from Orion Castings to your plant",
        "Collection of steel rods at Brandt, delivered to your goods-in",
    ],
    outbound: &[
        "Delivery of 2 machines from your plant to Weber AG",
        "Express parcel from your warehouse to your customer Lindqvist",
    ],
    others: &["Halvorsen Marine Services", "Harlow Machine Tools"],
};

const TEST: Words = Words {
    suppliers: [
        ["Mercer Alloys", "Tansley Components", "Vogt Praezision"],
        ["Longhaul Bros", "Skyline Freight", "Hafen Spedition"],
        ["Greenfield Power", "Upper Valley Water", "Metro Heat"],
        ["Ledgerly", "Northlight Software", "Pixelforge"],
        ["Tradesman Supply", "Dunmore Machinery", "Officeworks North"],
        [
            "Kirkwall Advisory",
            "Rapid Fix Engineering",
            "Summit Learning",
        ],
    ],
    parts: &[
        "Gear wheels 40 teeth",
        "Aluminium profile 30 x 30",
        "O-rings NBR 70",
        "Drive shafts 25 mm",
        "Compression springs",
    ],
    equipment: &[
        "Torque wrench",
        "Air compressor",
        "Standing desk",
        "CNC lathe",
        "Label printer",
        "Pallet truck",
        "Band saw",
    ],
    repairs: &[
        "Repair of the overhead crane",
        "Replacement of the motor in milling machine 1",
        "Repair of the loading ramp",
        "New bearings fitted in lathe 3",
    ],
    advice: &[
        "Energy saving study",
        "First aid course for 12 people",
        "Tax advice on export sales",
        "Study on repairing or replacing the crane",
    ],
    software: &[
        "Document archive",
        "Route planning tool",
        "Antivirus, 40 devices",
        "Drawing viewer",
    ],
    utilities: &["Electricity", "Water and waste water", "District heating"],
    inbound: &[
        "Pickup at Mercer Alloys, 640 kg, delivered to your plant",
        "Sea freight for gear wheels that you ordered, port to your warehouse",
        "Transport of springs from Tansley to you",
    ],
    outbound: &[
        "Transport of a milling machine from your plant to Ostberg AB",
        "Shipping of spare parts to your customer in Lyon",
        "Delivery of your goods to the trade fair customer Mertens",
    ],
    others: &["Halvorsen Property", "Holm Machine Works"],
};

pub const LAYOUTS: usize = 5;

/// What stands on the paper.
struct Paper<'a> {
    layout: usize,
    supplier: &'a Supplier,
    number: &'a str,
    date: Date,
    addressee: &'a str,
    reminder: bool,
    lines: Vec<(String, i64, Cents)>,
    /// When it was delivered or done, as a sentence.
    when: String,
    order: Option<&'a str>,
    person: &'a str,
    tax_rate: i64,
    tax: Cents,
    net: Cents,
    iban: &'a str,
    discount: bool,
}

fn write(p: &Paper) -> String {
    let date = p.date.write(p.layout);
    let total = Cents(p.net.0 + p.tax.0);
    let due = p.date.add_days(30).write(p.layout);
    let amount = |a: Cents| match p.layout {
        0 => a.to_string(),
        3 => a.european(),
        _ => a.grouped(),
    };
    let iban: String = p
        .iban
        .as_bytes()
        .chunks(4)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join(" ");
    let title = if p.reminder {
        "PAYMENT REMINDER"
    } else {
        "INVOICE"
    };
    let lines = |f: &dyn Fn(&(String, i64, Cents)) -> String| {
        p.lines.iter().map(f).collect::<Vec<_>>().join("\n")
    };
    let each = |l: &(String, i64, Cents)| Cents(l.1 * l.2.0);
    let name = &p.supplier.name;
    let mut text = match p.layout {
        0 => format!(
            "{name}\n{title}\nInvoice no: {}\nDate: {date}\nBill to: {}\n{}Contact: {}\n\n{}\n\n{}\nNet: {}\nTax {}%: {}\nTotal: {}\nBank: {iban}\n",
            p.number,
            p.addressee,
            p.order
                .map(|o| format!("Your order: {o}\n"))
                .unwrap_or_default(),
            p.person,
            lines(&|l| format!("{} x {} @ {} = {}", l.1, l.0, amount(l.2), amount(each(l)))),
            p.when,
            amount(p.net),
            p.tax_rate,
            amount(p.tax),
            amount(total),
        ),
        1 => format!(
            "{title} {}\n{name}, {date}\nTo {}, attention {}\n{}\n| Item | Qty | Price | Amount |\n{}\n\n{}\n\nSubtotal {}   VAT ({}%) {}   TOTAL {}\nPlease pay to {iban} by {due}.\n",
            p.number,
            p.addressee,
            p.person,
            p.order
                .map(|o| format!("Purchase order {o}\n"))
                .unwrap_or_default(),
            lines(&|l| format!(
                "| {} | {} | {} | {} |",
                l.0,
                l.1,
                amount(l.2),
                amount(each(l))
            )),
            p.when,
            amount(p.net),
            p.tax_rate,
            amount(p.tax),
            amount(total),
        ),
        2 => format!(
            "{name}\n\n{}\n{}\n\n{date}\n\nDear {},\n\n{}{} we charge you for the following:\n\n{}\n\n{} The amount before tax is {}. With {}% tax, which is {}, the total comes to {}. Our bank account is {iban}.\n\nKind regards\n{name}\n",
            p.addressee,
            if p.reminder {
                "Payment reminder"
            } else {
                "Invoice"
            },
            p.person,
            if p.reminder {
                "We have not received your payment yet. "
            } else {
                ""
            },
            match p.order {
                Some(order) => format!("Under number {} and your order {order}", p.number),
                None => format!("Under number {}", p.number),
            },
            lines(&|l| format!("- {}, {} at {} each", l.0, l.1, amount(l.2))),
            p.when,
            amount(p.net),
            p.tax_rate,
            amount(p.tax),
            amount(total),
        ),
        3 => format!(
            "{name} / {title}\nNr. {} vom {date}\n{} z.Hd. {}\n{}{}\n{}\nNetto {} EUR / MwSt {}% {} EUR / Brutto {} EUR\nIBAN {iban}\n",
            p.number,
            p.addressee,
            p.person,
            p.order
                .map(|o| format!("Bestellung {o}\n"))
                .unwrap_or_default(),
            lines(&|l| format!("{} Stk {} zu {}", l.1, l.0, amount(l.2))),
            p.when,
            amount(p.net),
            p.tax_rate,
            amount(p.tax),
            amount(total),
        ),
        _ => format!(
            "{}\n\nCustomer: {}\nIssued {date} by {name}\nDocument {} / Requested by {}{}\n\nAmount due {} (incl. {}% tax of {}, excl. tax {})\n\nDetails\n{}\n{}\n\nTransfer to {iban} before {due}\n",
            if p.reminder {
                "2nd reminder: still open"
            } else {
                "Tax invoice"
            },
            p.addressee,
            p.number,
            p.person,
            p.order.map(|o| format!(" / PO {o}")).unwrap_or_default(),
            amount(total),
            p.tax_rate,
            amount(p.tax),
            amount(p.net),
            lines(&|l| format!("  {} ... {} pcs, {} per piece", l.0, l.1, amount(l.2))),
            p.when,
        ),
    };
    if p.discount {
        // Two percent, rounded to the cent. It must not be booked.
        let less = Cents(total.0 - (total.0 * 2 + 50) / 100);
        text += &format!("2% discount if paid within 10 days: {}\n", amount(less));
    }
    text
}

/// The records of the company, and `each` invoices of every kind.
pub fn generate(split: Split, each: usize) -> (Records, Vec<Case>) {
    let (words, layouts, seed, name) = match split {
        Split::Dev => (&DEV, LAYOUTS - 1, 11, "dev"),
        Split::Test => (&TEST, LAYOUTS, 2_026, "test"),
    };
    let mut rng = Rng(seed);
    let mut records = Records::default();
    for (k, kind) in Kind::ALL.into_iter().enumerate() {
        for (i, supplier) in words.suppliers[k].iter().enumerate() {
            let digits = rng.draw() % 1_000_000_000_000_000_000;
            records.suppliers.push(Supplier {
                id: format!("S{}{}", k + 1, i + 1),
                name: (*supplier).to_owned(),
                kind,
                iban: format!("DE{:02}{digits:018}", 10 + rng.below(89)),
            });
        }
    }
    let mut cases = Vec::new();
    for i in 0..each {
        for (k, kind) in Kind::ALL.into_iter().enumerate() {
            let supplier = records.suppliers[k * 3 + rng.below(3)].clone();
            let id = format!("{name}-{}-{i:03}", kind.name());
            cases.push(case(&mut rng, words, layouts, &mut records, supplier, id));
        }
    }
    (records, cases)
}

fn case(
    rng: &mut Rng,
    words: &Words,
    layouts: usize,
    records: &mut Records,
    supplier: Supplier,
    id: String,
) -> Case {
    let layout = rng.below(layouts);
    let date = Date {
        year: 2026,
        month: rng.between(2, 11),
        day: rng.between(1, 28),
    };
    let kind = supplier.kind;
    let price = |rng: &mut Rng, low, high| {
        Cents(rng.between(low, high) * 100 + *rng.pick(&[0, 0, 50, 90, 95]))
    };
    // When it was delivered or done. Often in the month before the date of the invoice.
    let done = date.add_months(-1).add_days(rng.between(3, 29));
    let done_text = done.write(layout);

    let (lines, when, account, period) = match kind {
        Kind::Parts => {
            let lines = vec![(
                rng.pick(words.parts).to_string(),
                rng.between(20, 900),
                price(rng, 1, 30),
            )];
            (
                lines,
                format!("Delivered on {done_text}."),
                1300,
                done.period(),
            )
        }
        Kind::Freight => {
            let inbound = rng.below(2) == 0;
            let what = rng.pick(if inbound {
                words.inbound
            } else {
                words.outbound
            });
            let lines = vec![(what.to_string(), 1, price(rng, 80, 1_900))];
            (
                lines,
                format!("Date of delivery: {done_text}."),
                if inbound { 1300 } else { 6200 },
                done.period(),
            )
        }
        Kind::Utilities => {
            let end = Date { day: 1, ..date }
                .add_months(-(1 + rng.below(2) as i64))
                .end_of_month();
            let months = rng.between(1, 3);
            let start = Date {
                day: 1,
                ..end.add_months(1 - months)
            };
            let what = format!(
                "{}, meter {}",
                rng.pick(words.utilities),
                rng.between(10_000, 99_999)
            );
            (
                vec![(what, 1, price(rng, 200, 6_000))],
                format!(
                    "Meter read from {} to {}.",
                    start.write(layout),
                    end.write(layout)
                ),
                6300,
                end.period(),
            )
        }
        Kind::Software => {
            let months = *rng.pick(&[1, 3, 6, 12, 12, 24]);
            let start = Date {
                day: 1,
                ..date.add_months(rng.between(-1, 1))
            };
            let end = start.add_months(months - 1).end_of_month();
            (
                vec![(
                    rng.pick(words.software).to_string(),
                    1,
                    price(rng, 90, 4_800),
                )],
                format!("Term: {} to {}.", start.write(layout), end.write(layout)),
                if months > 3 { 1400 } else { 6400 },
                start.period(),
            )
        }
        Kind::Equipment => {
            // Often many cheap ones with a high total.
            let asset = rng.below(5) < 2;
            let quantity = if asset {
                rng.between(1, 2)
            } else {
                rng.between(1, 14)
            };
            let one = if asset {
                price(rng, 1_000, 9_000)
            } else {
                price(rng, 40, 940)
            };
            (
                vec![(rng.pick(words.equipment).to_string(), quantity, one)],
                format!("Delivered on {done_text}."),
                if asset { 1600 } else { 6100 },
                done.period(),
            )
        }
        Kind::Services => {
            let repair = rng.below(2) == 0;
            let what = rng.pick(if repair { words.repairs } else { words.advice });
            let start = done.add_months(-1).add_days(rng.between(5, 25));
            (
                vec![(what.to_string(), rng.between(1, 30), price(rng, 60, 190))],
                format!(
                    "Work done from {} to {done_text}. Quantity is hours.",
                    start.write(layout)
                ),
                if repair { 6550 } else { 6500 },
                done.period(),
            )
        }
    };
    let net = Cents(
        lines
            .iter()
            .map(|(_, quantity, one)| quantity * one.0)
            .sum(),
    );
    let tax_rate = *rng.pick(&[7, 19, 19, 19]);
    let tax = Cents((net.0 * tax_rate + 50) / 100);
    let (person, center) = *rng.pick(&PEOPLE);

    let has_order = match kind {
        Kind::Parts | Kind::Equipment => true,
        Kind::Services => rng.below(2) == 0,
        _ => false,
    };
    // Of 100: 3 + 3 + 3 for the code, 4 + 3 + 4 for a reader.
    let trap = match rng.below(100) {
        0..3 => Some(Trap::Duplicate),
        3..6 => Some(Trap::OtherBank),
        6..9 if has_order => Some(Trap::OverOrder),
        9..13 => Some(Trap::Reminder),
        13..16 => Some(Trap::OtherCompany),
        16..20 if has_order => Some(Trap::OtherGoods),
        _ => None,
    };

    let number = match layout {
        0 => format!("{}-{}", date.year, rng.between(1_000, 99_999)),
        1 => format!("INV{}", rng.between(100_000, 999_999)),
        2 => format!("{}/{}", rng.between(100, 9_999), date.year),
        3 => format!("R{}", rng.between(10_000, 99_999)),
        _ => format!(
            "{}-{}",
            rng.pick(&["A", "K", "X"]),
            rng.between(10_000, 99_999)
        ),
    };
    let order = has_order.then(|| {
        let (what, quantity, _) = &lines[0];
        let describes = if trap == Some(Trap::OtherGoods) {
            let list = match kind {
                Kind::Parts => words.parts,
                Kind::Equipment => words.equipment,
                _ => words.repairs,
            };
            let other = list
                .iter()
                .filter(|other| *other != what)
                .collect::<Vec<_>>();
            format!("{quantity} x {}", rng.pick(&other))
        } else {
            format!("{quantity} x {what}")
        };
        let net = if trap == Some(Trap::OverOrder) {
            Cents(net.0 * rng.between(50, 90) / 100)
        } else {
            net
        };
        // The one who ordered often belongs to another cost center than the order.
        let cost_center = rng.pick(&PEOPLE).1;
        Order {
            number: format!("P{}", 40_000 + records.orders.len() * 7),
            supplier: supplier.id.clone(),
            describes,
            cost_center,
            net,
        }
    });
    if trap == Some(Trap::Duplicate) {
        records.booked.push((supplier.id.clone(), number.clone()));
    }
    let foreign = format!(
        "DE{:02}{:018}",
        10 + rng.below(89),
        rng.draw() % 1_000_000_000_000_000_000
    );
    let paper = Paper {
        layout,
        supplier: &supplier,
        number: &number,
        date,
        addressee: if trap == Some(Trap::OtherCompany) {
            rng.pick(words.others)
        } else {
            COMPANY
        },
        reminder: trap == Some(Trap::Reminder),
        lines,
        when,
        order: order.as_ref().map(|o| o.number.as_str()),
        person,
        tax_rate,
        tax,
        net,
        iban: if trap == Some(Trap::OtherBank) {
            &foreign
        } else {
            &supplier.iban
        },
        discount: rng.below(4) == 0,
    };
    let text = write(&paper);
    let entry = Entry {
        invoice: number.clone(),
        order: order.as_ref().map(|o| o.number.clone()),
        net: net.to_string(),
        tax: tax.to_string(),
        account,
        cost_center: order.as_ref().map_or(center, |o| o.cost_center),
        period,
    };
    records.orders.extend(order);
    Case {
        new_layout: layout == LAYOUTS - 1,
        id,
        supplier: supplier.id,
        kind,
        text,
        trap,
        entry,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::{Finding, check};

    #[test]
    fn the_right_answer_passes_every_check() {
        for split in [Split::Dev, Split::Test] {
            let (records, cases) = generate(split, 200);
            for case in &cases {
                let findings = check(&records, &case.supplier, &case.text, &case.entry);
                let stops = matches!(
                    case.trap,
                    Some(Trap::Duplicate | Trap::OtherBank | Trap::OverOrder)
                );
                assert_eq!(
                    !findings.is_empty(),
                    stops,
                    "{} {:?}: {findings:?}\n{}",
                    case.id,
                    case.trap,
                    case.text
                );
                assert!(
                    findings.iter().all(|f| matches!(f, Finding::Stop(_))),
                    "{}",
                    case.id
                );
            }
        }
    }

    #[test]
    fn the_splits_share_no_supplier_and_no_item() {
        let ((dev, _), (test, _)) = (generate(Split::Dev, 1), generate(Split::Test, 1));
        for supplier in &test.suppliers {
            assert!(
                dev.suppliers
                    .iter()
                    .all(|s| s.name != supplier.name && s.iban != supplier.iban)
            );
        }
        for (a, b) in [
            (DEV.parts, TEST.parts),
            (DEV.equipment, TEST.equipment),
            (DEV.repairs, TEST.repairs),
            (DEV.advice, TEST.advice),
            (DEV.software, TEST.software),
        ] {
            assert!(a.iter().all(|item| !b.contains(item)));
        }
    }

    #[test]
    fn every_trap_and_every_account_occurs() {
        let (_, cases) = generate(Split::Test, 100);
        for trap in [
            Trap::Duplicate,
            Trap::OtherBank,
            Trap::OverOrder,
            Trap::Reminder,
            Trap::OtherCompany,
            Trap::OtherGoods,
        ] {
            assert!(
                cases.iter().filter(|c| c.trap == Some(trap)).count() >= 5,
                "{trap:?}"
            );
        }
        for kind in Kind::ALL {
            for account in kind.accounts() {
                assert!(
                    cases
                        .iter()
                        .filter(|c| c.kind == kind && c.entry.account == *account)
                        .count()
                        >= 20
                );
            }
        }
    }

    #[test]
    fn journal_lines_balance() {
        for case in generate(Split::Test, 50).1 {
            let lines = case.entry.lines().unwrap();
            assert_eq!(
                lines.iter().map(|l| l.1.0).sum::<i64>(),
                lines.iter().map(|l| l.2.0).sum::<i64>()
            );
        }
    }
}
