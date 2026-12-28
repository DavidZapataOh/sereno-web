//! A receipt says what the rules answered, and can be checked years later.

use common::{Currency, Money};
use fiscal::{FiscalError, Question, Receipt, ReplayError, package, packages};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Case {
    question: Question,
    receipt: Receipt,
}

/// Written apart, in Python, from the law and the package: over some limits,
/// responsible for VAT and nothing else, and in the simple regime.
const FILING: &str = include_str!("receipts/filing-1.json");
/// The same way: one contract, less than the minimum wage, twelve days of a
/// month, each side of the funds and of who pays the risk, exempt from
/// pension, and before and after the reform of 2027.
const CONTRIBUTIONS: &str = include_str!("receipts/contributions-1.json");

fn cases(text: &str) -> serde_json::Result<Vec<Case>> {
    serde_json::from_str(text)
}

fn case() -> Case {
    cases(FILING).expect("the cases").remove(0)
}

#[test]
fn a_receipt_is_the_one_anybody_would_compute() {
    for (text, count) in [(FILING, 3), (CONTRIBUTIONS, 15)] {
        let written: Vec<Value> = serde_json::from_str(text).expect("JSON");
        assert_eq!(written.len(), count);
        for (case, written) in cases(text).expect("the cases").iter().zip(written) {
            let Case { question, receipt } = case;
            let then = packages().iter().find(|package| {
                package.id == receipt.package && package.revision == receipt.revision
            });
            let then = then.expect("a revision is never removed");
            assert_eq!(then.receipt(question).as_ref(), Ok(receipt));
            assert_eq!(receipt.replay(question), Ok(()));
            let read = json!({ "question": question, "receipt": receipt });
            assert_eq!(read, written);
        }
    }
}

#[test]
fn a_receipt_that_was_touched_is_told_apart() {
    let Case { question, receipt } = case();

    let mut other = receipt.clone();
    other.answer["filing@1"]["must_file"] = json!(false);
    assert_eq!(other.replay(&question), Err(ReplayError::OtherAnswer));
    let mut other = receipt.clone();
    other.answer["filing@1"]["limits"][1]["source"]["norm"] = json!("Another law");
    assert_eq!(other.replay(&question), Err(ReplayError::OtherAnswer));
    let mut other = receipt.clone();
    other.revision = 2;
    assert_eq!(other.replay(&question), Err(ReplayError::OtherAnswer));
    let mut other = receipt.clone();
    other.package_hash = "00".repeat(32);
    assert_eq!(other.replay(&question), Err(ReplayError::UnknownPackage));

    let Question::Filing(mut facts) = question else {
        panic!("another question");
    };
    facts.simple_regime = true;
    let asked = Question::Filing(facts);
    assert_eq!(receipt.replay(&asked), Err(ReplayError::OtherQuestion));
}

#[test]
fn what_cannot_be_answered_has_no_receipt() {
    let Question::Filing(mut facts) = case().question else {
        panic!("another question");
    };
    facts.equity = Money::new(100, Currency::USD);
    let co = package("co-2026").expect("the package");
    let refused = co.receipt(&Question::Filing(facts));
    assert_eq!(refused, Err(FiscalError::NotPesos("filing_equity")));
}

#[test]
fn a_question_nobody_wrote_a_rule_for_is_refused() {
    for (from, to) in [
        ("\"filing@1\"", "\"filing@2\""),
        ("\"simple_regime\": false\n", "\"simple\": false\n"),
        ("\"18000000000\"", "18000000000"),
        ("sereno.receipt/v1", "sereno.receipt/v2"),
    ] {
        assert!(FILING.contains(from), "{from}");
        let changed = FILING.replacen(from, to, 1);
        assert!(cases(&changed).is_err(), "{to}");
    }
}
