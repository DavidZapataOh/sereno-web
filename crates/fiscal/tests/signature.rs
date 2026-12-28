use common::{Currency, Money};
use ed25519_dalek::{Signer, SigningKey};
use fiscal::{FilingFacts, PublicKey, Question, Receipt, SignatureError, SignedReceipt, packages};
use serde_json::{Value, json};
use time::{OffsetDateTime, macros::datetime};

const ISSUED: OffsetDateTime = datetime!(2026-12-27 19:30:15.5 -5);

fn secret(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn public(id: &str, seed: u8) -> PublicKey {
    PublicKey {
        id: id.to_owned(),
        bytes: secret(seed).verifying_key().to_bytes(),
    }
}

fn question() -> Question {
    let pesos = |amount: i64| Money::new(amount * 100, Currency::COP);
    Question::Filing(FilingFacts {
        equity: pesos(0),
        income: pesos(74_000_000),
        card_spending: pesos(0),
        purchases: pesos(0),
        deposits: pesos(0),
        vat_responsible: false,
        simple_regime: false,
    })
}

fn receipt() -> Receipt {
    packages()[0].receipt(&question()).expect("a receipt")
}

fn signed() -> SignedReceipt {
    receipt().sign(ISSUED, "receipts-1", |message| {
        secret(1).sign(message).to_bytes()
    })
}

#[test]
fn a_receipt_kept_as_text_is_still_known_as_ours() {
    let text = serde_json::to_string(&signed()).expect("text");
    assert!(
        text.contains(r#""issued_at":"2026-12-28T00:30:15.5Z""#),
        "{text}"
    );
    let kept: SignedReceipt = serde_json::from_str(&text).expect("a signed receipt");
    // A key of later does not take away the ones of before.
    let keys = [public("receipts-2", 2), public("receipts-1", 1)];
    let (ours, issued_at) = kept.verify(&keys).expect("signed");
    assert_eq!((ours, issued_at), (&receipt(), ISSUED));
    assert_eq!(ours.replay(&question()), Ok(()));
}

#[test]
fn another_key_does_not_pass_for_ours() {
    let check = |keys: &[PublicKey]| signed().verify(keys).map(drop);
    assert_eq!(check(&[]), Err(SignatureError::UnknownKey));
    let named_otherwise = [public("receipts-2", 1)];
    assert_eq!(check(&named_otherwise), Err(SignatureError::UnknownKey));
    let taken_name = [public("receipts-1", 2)];
    assert_eq!(check(&taken_name), Err(SignatureError::Invalid));

    // The neutral point of the curve: without the strict check, this signature
    // is good for anything.
    let neutral = |length: usize| [vec![1], vec![0; length - 1]].concat();
    let anything = receipt().sign(ISSUED, "receipts-1", |_| {
        neutral(64).try_into().expect("64 bytes")
    });
    let weak = PublicKey {
        id: "receipts-1".to_owned(),
        bytes: neutral(32).try_into().expect("32 bytes"),
    };
    let checked = anything.verify(&[weak]).map(drop);
    assert_eq!(checked, Err(SignatureError::Invalid));
}

/// Every value within, however deep, as a pointer to it.
fn leaves(value: &Value, at: &str, found: &mut Vec<String>) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                leaves(value, &format!("{at}/{name}"), found);
            }
        }
        Value::Array(items) => {
            for (i, value) in items.iter().enumerate() {
                leaves(value, &format!("{at}/{i}"), found);
            }
        }
        _ => found.push(at.to_owned()),
    }
}

#[test]
fn nothing_in_it_can_be_changed() {
    let whole = serde_json::to_value(signed()).expect("JSON");
    // Both names are known, with the same key: only the text tells them apart.
    let keys = [public("receipts-1", 1), public("receipts-2", 1)];
    let mut found = Vec::new();
    leaves(&whole, "", &mut found);
    assert!(found.len() > 10, "{found:?}");
    for place in found {
        let mut changed = whole.clone();
        let value = changed.pointer_mut(&place).expect("a value");
        *value = match (place.as_str(), &*value) {
            // There is one schema, and it does not read any other.
            ("/receipt/schema", _) => continue,
            ("/key", _) => json!("receipts-2"),
            ("/issued_at", _) => json!("2026-12-28T00:30:16.5Z"),
            (_, Value::String(text)) => {
                let last = if text.ends_with('0') { "1" } else { "0" };
                json!(format!("{}{last}", &text[..text.len() - 1]))
            }
            (_, Value::Bool(value)) => json!(!value),
            (_, Value::Number(number)) => json!(number.as_i64().expect("whole") + 1),
            (_, other) => panic!("{place}: {other}"),
        };
        let changed: SignedReceipt = serde_json::from_value(changed).expect("the same shape");
        let checked = changed.verify(&keys).map(drop);
        assert_eq!(checked, Err(SignatureError::Invalid), "{place}");
    }
}

#[test]
fn a_signature_has_one_text_and_nothing_goes_beside_it() {
    let whole = serde_json::to_value(signed()).expect("JSON");
    let text = whole["signature"].as_str().expect("text").to_owned();
    for other in [
        text.to_uppercase(),
        format!("{text}00"),
        text[2..].to_owned(),
        "é".repeat(64),
        String::new(),
    ] {
        let mut changed = whole.clone();
        changed["signature"] = json!(other);
        let changed: SignedReceipt = serde_json::from_value(changed).expect("the same shape");
        let checked = changed.verify(&[public("receipts-1", 1)]).map(drop);
        assert_eq!(checked, Err(SignatureError::Invalid), "{other}");
    }
    let mut more = whole;
    more["note"] = json!("not signed");
    assert!(serde_json::from_value::<SignedReceipt>(more).is_err());
}

/// One of the first ones, as it was kept: the format can never change.
#[test]
fn what_was_signed_once_is_always_known() {
    let kept: SignedReceipt =
        serde_json::from_str(include_str!("signed-receipt.json")).expect("a signed receipt");
    let (_, issued_at) = kept.verify(&[public("receipts-1", 1)]).expect("signed");
    assert_eq!(issued_at, ISSUED);
}
