//! Who must file for 2026, one peso around each limit.

use common::{Currency, Money};
use fiscal::{
    FilingFacts, FilingFacts2, FiscalError, Known, Package, Question, TaxableIncome, Value,
    Verdict, package,
};
use proptest::prelude::*;
use serde_json::json;
use time::macros::date;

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
    simple_regime: false,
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
                assert_eq!(limit.exceeded, files && limit.name == name, "{name}");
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
        (limit.name, limit.uvt, limit.limit, limit.inclusive, law)
    });
    let limit = pesos(LIMIT);
    assert_eq!(
        said,
        [
            (
                "filing_equity",
                4_500,
                pesos(EQUITY),
                false,
                "art. 592 num. 1 ET)"
            ),
            ("filing_income", 1_400, limit, true, "art. 592 num. 1 ET)"),
            (
                "filing_card_spending",
                1_400,
                limit,
                false,
                "art. 594-3 lit. a ET)"
            ),
            (
                "filing_purchases",
                1_400,
                limit,
                false,
                "art. 594-3 lit. b ET)"
            ),
            (
                "filing_deposits",
                1_400,
                limit,
                false,
                "art. 594-3 lit. c ET)"
            ),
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
    assert!(filing.must_file && filing.limits.iter().all(|limit| !limit.exceeded));
    assert!(filing.vat_responsible.met && !filing.simple_regime.met);
    let article = &filing.vat_responsible.source.article;
    assert_eq!(article, "art. 1.6.1.13.2.7 num. 2 (art. 592 num. 1 ET)");
}

#[test]
fn who_is_in_the_simple_regime_never_files_this_return() {
    let filing = co().filing(&FilingFacts {
        income: pesos(LIMIT * 2),
        vat_responsible: true,
        simple_regime: true,
        ..NOTHING
    });
    let filing = filing.expect("an answer");
    assert!(!filing.must_file && filing.simple_regime.met);
    assert!(filing.limits[1].exceeded && filing.vat_responsible.met);
    let article = &filing.simple_regime.source.article;
    assert_eq!(article, "art. 1.6.1.13.2.7 num. 4");
}

#[test]
fn the_limits_are_those_of_the_last_day_of_the_year() {
    let mut changed = co().clone();
    let uvt = changed.parameters.get_mut("uvt").expect("the UVT");
    uvt.push(uvt[0].clone());
    uvt[0].to = date!(2026 - 12 - 30);
    uvt[1].from = date!(2026 - 12 - 31);
    uvt[1].value = Value::Pesos(100_000);
    assert_eq!(changed.check(), Ok(()));
    let filing = changed.filing(&NOTHING).expect("an answer");
    assert_eq!(filing.limits[1].limit, pesos(140_000_000));
}

#[test]
fn a_year_whose_uvt_is_not_known_has_no_answer() {
    let next = package("co-2027").expect("the package");
    let facts = FilingFacts2 {
        year: NOTHING,
        taxable_income: None,
    };
    let missing = next.filing_2(&facts).expect_err("no answer");
    assert!(matches!(missing, FiscalError::UnknownParameter { .. }));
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
    let mut figure = co().clone();
    let uvt = figure.parameters["uvt"].clone();
    let simple = "filing_simple_regime";
    figure.parameters.insert(simple.to_owned(), uvt);
    assert!(matches!(
        figure.filing(&NOTHING),
        Err(FiscalError::WrongUnit { name, .. }) if name == simple
    ));
}

/// 2027 with the limits of the Ley 2646 and a UVT of 50,000 pesos, that of no
/// year, but for its first day.
fn reformed() -> Package {
    let mut package = package("co-2027").expect("the package").clone();
    let days = package.parameters["minimum_wage"][0].clone();
    let mut set = |name: &str, value| {
        let mut parameter = days.clone();
        parameter.value = value;
        name.clone_into(&mut parameter.source.article);
        package.parameters.insert(name.to_owned(), vec![parameter]);
    };
    set("filing_taxable_income", Value::Uvt(720));
    set("filing_equity", Value::Uvt(4_500));
    set("filing_income", Value::Uvt(1_040));
    for name in ["card_spending", "purchases", "deposits"] {
        set(&format!("filing_{name}"), Value::Uvt(1_400));
    }
    set("filing_vat_responsible", Value::Rule);
    set("filing_simple_regime", Value::Rule);
    set("uvt", Value::Pesos(50_000));
    let uvt = package.parameters.get_mut("uvt").expect("the UVT");
    uvt.insert(0, uvt[0].clone());
    uvt[0].value = Value::Pesos(1);
    uvt[0].to = date!(2027 - 01 - 01);
    uvt[1].from = date!(2027 - 01 - 02);
    assert_eq!(package.check(), Ok(()));
    package
}

fn verdict(year: FilingFacts, taxable_income: Option<Known>) -> Verdict {
    let facts = FilingFacts2 {
        year,
        taxable_income,
    };
    reformed().filing_2(&facts).expect("an answer").verdict
}

const TAXABLE: i64 = 36_000_000;

#[test]
fn since_the_reform_the_taxable_income_makes_somebody_file_too() {
    use Known::{AtMost, Exactly};
    use Verdict::{DependsOnTaxableIncome, MustFile, NeedNotFile};
    for (known, expected, exceeded) in [
        (Some(Exactly(pesos(TAXABLE))), NeedNotFile, Some(false)),
        (Some(Exactly(pesos(TAXABLE + 1))), MustFile, Some(true)),
        (Some(AtMost(pesos(TAXABLE))), NeedNotFile, Some(false)),
        (
            Some(AtMost(pesos(TAXABLE + 1))),
            DependsOnTaxableIncome,
            None,
        ),
        (None, DependsOnTaxableIncome, None),
    ] {
        let facts = FilingFacts2 {
            year: NOTHING,
            taxable_income: known,
        };
        let package = reformed();
        let filing = package.filing_2(&facts).expect("an answer");
        assert_eq!(filing.verdict, expected, "{known:?}");
        let TaxableIncome {
            amount,
            uvt,
            limit,
            exceeded: over,
            source,
        } = filing.taxable_income;
        assert_eq!((amount, over), (known, exceeded));
        assert_eq!((uvt, limit), (720, pesos(TAXABLE)));
        assert_eq!(source.article, "filing_taxable_income");
    }
}

#[test]
fn a_taxable_income_not_said_is_missed_only_when_it_decides() {
    let firsts = [225_000_001, 52_000_000, 70_000_001, 70_000_001, 70_000_001];
    for ((name, change, _), first) in LIMITS.into_iter().zip(firsts) {
        let mut facts = NOTHING;
        change(&mut facts, pesos(first));
        assert_eq!(verdict(facts, None), Verdict::MustFile, "{name}");
        change(&mut facts, pesos(first - 1));
        let depends = Verdict::DependsOnTaxableIncome;
        assert_eq!(verdict(facts, None), depends, "{name}");
    }
    let vat = FilingFacts {
        vat_responsible: true,
        ..NOTHING
    };
    assert_eq!(verdict(vat, None), Verdict::MustFile);
    let simple = FilingFacts {
        simple_regime: true,
        ..vat
    };
    let much = Some(Known::Exactly(pesos(TAXABLE * 2)));
    for known in [None, much] {
        assert_eq!(verdict(simple, known), Verdict::NeedNotFile);
    }
}

#[test]
fn each_version_answers_only_the_years_of_its_law() {
    let facts = FilingFacts2 {
        year: NOTHING,
        taxable_income: None,
    };
    let before = co().filing_2(&facts);
    assert!(matches!(before, Err(FiscalError::UnknownParameter { .. })));
    let refused = FiscalError::NotCovered("the limit of taxable income");
    assert_eq!(reformed().filing(&NOTHING), Err(refused));
}

#[test]
fn a_taxable_income_is_an_amount_of_pesos() {
    for wrong in [pesos(-1), Money::new(100, Currency::USD)] {
        for known in [Known::Exactly(wrong), Known::AtMost(wrong)] {
            let package = reformed();
            let refused = package.filing_2(&FilingFacts2 {
                year: NOTHING,
                taxable_income: Some(known),
            });
            let error = FiscalError::NotPesos("filing_taxable_income");
            assert_eq!(refused, Err(error));
        }
    }
}

#[test]
fn the_new_question_and_its_answer_have_these_names() {
    let mut asked = json!({ "filing@2": {
        "year": NOTHING,
        "taxable_income": { "at_most": pesos(TAXABLE + 1) },
    } });
    let question = serde_json::from_value(asked.clone()).expect("a question");
    let answer = reformed().receipt(&question).expect("a receipt").answer;
    assert_eq!(answer["filing@2"]["verdict"], "depends_on_taxable_income");
    let taxable = &answer["filing@2"]["taxable_income"];
    assert_eq!(taxable["amount"], asked["filing@2"]["taxable_income"]);
    assert!(taxable["exceeded"].is_null());
    asked["filing@2"]["year"]["other"] = json!(true);
    assert!(serde_json::from_value::<Question>(asked).is_err());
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
