//! A receipt says what the rules answered, and can be checked years later.

use fiscal::{FiscalError, Question, Receipt, ReplayError, package, packages};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Case {
    question: Question,
    receipt: Receipt,
}

/// Written apart, in Python, from the law and the package.
const FILING: &str = include_str!("receipts/filing-1.json");

fn case() -> Case {
    serde_json::from_str(FILING).expect("a case")
}

#[test]
fn a_receipt_is_the_one_anybody_would_compute() {
    let Case { question, receipt } = case();
    let then = packages()
        .iter()
        .find(|package| package.id == "co-2026" && package.revision == 1);
    let then = then.expect("a revision is never removed");
    assert_eq!(then.receipt(&question), Ok(receipt.clone()));
    assert_eq!(receipt.replay(&question), Ok(()));

    let written: Value = serde_json::from_str(FILING).expect("JSON");
    assert_eq!(
        serde_json::to_value(&question).ok().as_ref(),
        written.get("question")
    );
    assert_eq!(
        serde_json::to_value(&receipt).ok().as_ref(),
        written.get("receipt")
    );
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

    let Question::Filing(mut facts) = question;
    facts.simple_regime = true;
    let asked = Question::Filing(facts);
    assert_eq!(receipt.replay(&asked), Err(ReplayError::OtherQuestion));
}

#[test]
fn what_cannot_be_answered_has_no_receipt() {
    let dollars = FILING.replacen("COP", "USD", 1);
    let Case { question, receipt } = serde_json::from_str(&dollars).expect("a case");
    let refused = FiscalError::NotPesos("filing_equity");
    let co = package("co-2026").expect("the package");
    assert_eq!(co.receipt(&question), Err(refused));
    let refused = FiscalError::NotPesos("filing_equity");
    assert_eq!(receipt.replay(&question), Err(ReplayError::Fiscal(refused)));
}

#[test]
fn a_question_nobody_wrote_a_rule_for_is_refused() {
    for (from, to) in [
        (
            "\"question\": {\n    \"filing@1\"",
            "\"question\": {\n    \"filing@2\"",
        ),
        ("\"simple_regime\": false\n", "\"simple\": false\n"),
        ("\"18000000000\"", "18000000000"),
        ("sereno.receipt/v1", "sereno.receipt/v2"),
    ] {
        assert!(FILING.contains(from), "{from}");
        let changed = FILING.replacen(from, to, 1);
        assert!(serde_json::from_str::<Case>(&changed).is_err(), "{to}");
    }
}
