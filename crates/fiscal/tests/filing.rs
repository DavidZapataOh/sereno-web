//! Who must file for 2026, one peso around each limit.

use common::{Currency, Money};
use fiscal::{FilingFacts, FiscalError, Package, package};
use proptest::prelude::*;

/// 1,400 and 4,500 UVT of 52,374 pesos, rounded to the thousand by article 868.
const LIMIT: i64 = 73_324_000;
const EQUITY: i64 = 235_683_000;

const fn pesos(amount: i64) -> Money {
    Money::new(amount * 100, Currency::COP)
}

fn co() -> &'static Package {
    package("co-2026").expect("the package")
}

const NOTHING: FilingFacts = FilingFacts {
    equity: pesos(0),
    income: pesos(0),
    card_spending: pesos(0),
    purchases: pesos(0),
    deposits: pesos(0),
    vat_responsible: false,
};

type Change = fn(&mut FilingFacts, Money);

/// Each fact, its parameter and the first peso that makes somebody file.
const LIMITS: [(&str, Change, i64); 5] = [
    ("filing_equity", |f, m| f.equity = m, EQUITY + 1),
    ("filing_income", |f, m| f.income = m, LIMIT),
    (
        "filing_card_spending",
        |f, m| f.card_spending = m,
        LIMIT + 1,
    ),
    ("filing_purchases", |f, m| f.purchases = m, LIMIT + 1),
    ("filing_deposits", |f, m| f.deposits = m, LIMIT + 1),
];

#[test]
fn each_limit_alone_makes_somebody_file_from_its_first_peso() {
    for (name, change, first) in LIMITS {
        for (amount, files) in [(first - 1, false), (first, true)] {
            let mut facts = NOTHING;
            change(&mut facts, pesos(amount));
            let filing = co().filing(&facts).expect("an answer");
            assert_eq!(filing.must_file, files, "{name} {amount}");
            for limit in &filing.limits {
                assert_eq!(limit.reached, files && limit.name == name, "{name}");
                let own = if limit.name == name { amount } else { 0 };
                assert_eq!(limit.amount, pesos(own), "{name}");
            }
        }
    }
}

#[test]
fn the_answer_says_each_limit_and_its_norm() {
    let filing = co().filing(&NOTHING).expect("an answer");
    assert!(!filing.must_file);
    let said = filing.limits.each_ref().map(|limit| {
        let law = limit
            .source
            .article
            .split_once('(')
            .expect("the Estatuto")
            .1;
        (limit.name, limit.uvt, limit.limit, law)
    });
    let limit = pesos(LIMIT);
    assert_eq!(
        said,
        [
            ("filing_equity", 4_500, pesos(EQUITY), "art. 592 num. 1 ET)"),
            ("filing_income", 1_400, limit, "art. 592 num. 1 ET)"),
            (
                "filing_card_spending",
                1_400,
                limit,
                "art. 594-3 lit. a ET)"
            ),
            ("filing_purchases", 1_400, limit, "art. 594-3 lit. b ET)"),
            ("filing_deposits", 1_400, limit, "art. 594-3 lit. c ET)"),
        ]
    );
}

#[test]
fn who_is_responsible_for_vat_files_whatever_they_had() {
    let filing = co().filing(&FilingFacts {
        vat_responsible: true,
        ..NOTHING
    });
    let filing = filing.expect("an answer");
    assert!(filing.must_file && filing.limits.iter().all(|limit| !limit.reached));
}

#[test]
fn what_is_not_an_amount_of_pesos_is_refused() {
    for (name, change, _) in LIMITS {
        for wrong in [pesos(-1), Money::new(100, Currency::USD)] {
            let mut facts = NOTHING;
            change(&mut facts, wrong);
            assert_eq!(co().filing(&facts), Err(FiscalError::NotPesos(name)));
        }
    }
}

#[test]
fn a_limit_missing_or_in_another_unit_is_never_guessed() {
    let mut without = co().clone();
    without.parameters.remove("filing_deposits");
    assert!(matches!(
        without.filing(&NOTHING),
        Err(FiscalError::UnknownParameter { name, .. }) if name == "filing_deposits"
    ));
    let mut mixed = co().clone();
    let uvt = mixed.parameters["uvt"].clone();
    mixed.parameters.insert("filing_income".to_owned(), uvt);
    assert!(matches!(
        mixed.filing(&NOTHING),
        Err(FiscalError::WrongUnit { name, .. }) if name == "filing_income"
    ));
}

proptest! {
    #[test]
    fn having_more_never_frees_anybody(amounts in prop::array::uniform5(0..400_000_000_i64), which in 0..5_usize, more in 0..400_000_000_i64) {
        let mut facts = NOTHING;
        for ((_, change, _), amount) in LIMITS.iter().zip(amounts) {
            change(&mut facts, pesos(amount));
        }
        let before = co().filing(&facts).expect("an answer").must_file;
        LIMITS[which].1(&mut facts, pesos(amounts[which] + more));
        prop_assert!(co().filing(&facts).expect("an answer").must_file >= before);
    }
}
