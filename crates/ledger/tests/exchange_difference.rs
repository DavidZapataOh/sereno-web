//! Sixty histories of dollars that come in and leave, at the official rates
//! of their days. What each should give was worked out apart from this code,
//! with decimal arithmetic.

use std::collections::BTreeMap;

use common::{
    Currency::{COP, USD},
    Money,
};
use ledger::{Conversion, Holding, LotMethod, Movement, Rate};
use time::{Date, macros::format_description};

const CASES: &str = include_str!("exchange_difference.csv");

fn cents(text: &str) -> i64 {
    let (whole, fraction) = text.split_once('.').expect("two decimals");
    assert_eq!(fraction.len(), 2, "{text}");
    format!("{whole}{fraction}").parse().expect("an amount")
}

#[test]
fn every_case_matches_to_the_cent() {
    let mut cases: BTreeMap<&str, Vec<Vec<&str>>> = BTreeMap::new();
    for line in CASES.lines().skip(1) {
        let fields: Vec<_> = line.split(',').collect();
        cases.entry(fields[0]).or_default().push(fields);
    }
    assert_eq!(cases.len(), 60);
    for (case, rows) in cases {
        let movements: Vec<_> = (1..)
            .zip(&rows)
            .map(|(sequence, row)| Movement {
                sequence,
                amount: Money::new(cents(row[3]), USD),
                rate: Rate {
                    base: USD,
                    quote: COP,
                    day: Date::parse(row[1], format_description!("[year]-[month]-[day]"))
                        .expect("a day"),
                    value: row[2].parse().expect("a rate"),
                },
                opening: row[4] == "yes",
            })
            .collect();
        for (method, column) in [
            (LotMethod::FirstInFirstOut, 6),
            (LotMethod::WeightedAverage, 7),
        ] {
            let holding = Holding::follow(USD, COP, movements.clone(), method).expect("fits");
            let mut left = 0;
            for disposal in &holding.disposals {
                let row = &rows[usize::try_from(disposal.sequence).expect("small") - 1];
                let difference = disposal.difference().expect("fits").amount_minor();
                assert_eq!(difference, cents(row[column]), "{case}, {}", disposal.day);
                assert_eq!(disposal.uncovered.amount_minor(), cents(row[8]), "{case}");
                left += 1;
            }
            assert_eq!(left, rows.iter().filter(|row| !row[8].is_empty()).count());
        }
        for (movement, row) in movements.iter().zip(&rows) {
            if row[5].is_empty() {
                continue;
            }
            let conversion = Conversion {
                sequence: movement.sequence,
                day: movement.rate.day,
                sold: movement.amount.checked_neg().expect("fits"),
                bought: Money::new(cents(row[5]), COP),
                official: Some(movement.rate),
            };
            let cost = conversion.spread().expect("fits").expect("a rate");
            assert_eq!(cost.amount_minor(), cents(row[9]), "{case}");
        }
    }
}
