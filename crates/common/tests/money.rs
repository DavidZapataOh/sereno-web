use common::{Currency, Money, MoneyError};
use proptest::prelude::*;

#[test]
fn add_same_currency() {
    assert_eq!(
        Money::new(150, Currency::COP).checked_add(Money::new(-50, Currency::COP)),
        Ok(Money::new(100, Currency::COP))
    );
}

#[test]
fn add_currency_mismatch() {
    assert_eq!(
        Money::new(1, Currency::COP).checked_add(Money::new(1, Currency::USD)),
        Err(MoneyError::CurrencyMismatch {
            left: Currency::COP,
            right: Currency::USD
        })
    );
}

#[test]
fn add_overflow() {
    assert_eq!(
        Money::new(i64::MAX, Currency::COP).checked_add(Money::new(1, Currency::COP)),
        Err(MoneyError::Overflow)
    );
}

#[test]
fn neg_min_overflows() {
    assert_eq!(
        Money::new(i64::MIN, Currency::USD).checked_neg(),
        Err(MoneyError::Overflow)
    );
}

#[test]
fn neg_flips_sign() {
    assert_eq!(
        Money::new(5, Currency::USD).checked_neg(),
        Ok(Money::new(-5, Currency::USD))
    );
}

#[test]
fn currency_basics() {
    assert_eq!(Currency::COP.minor_unit_exponent(), 2);
    assert_eq!(Currency::USD.minor_unit_exponent(), 2);
    assert_eq!("COP".parse::<Currency>(), Ok(Currency::COP));
    assert_eq!("USD".parse::<Currency>(), Ok(Currency::USD));
    assert!("cop".parse::<Currency>().is_err());
    assert!("EUR".parse::<Currency>().is_err());
    assert_eq!(Currency::COP.to_string(), "COP");
}

#[test]
fn serializes_amount_as_string() {
    assert_eq!(
        serde_json::to_string(&Money::new(i64::MAX, Currency::COP)).unwrap(),
        r#"{"amount_minor":"9223372036854775807","currency":"COP"}"#
    );
}

#[test]
fn deserializes_canonical_json() {
    let m: Money = serde_json::from_str(r#"{"amount_minor":"-42","currency":"USD"}"#).unwrap();
    assert_eq!(m, Money::new(-42, Currency::USD));
    let z: Money = serde_json::from_str(r#"{"amount_minor":"0","currency":"COP"}"#).unwrap();
    assert_eq!(z, Money::new(0, Currency::COP));
    let min: Money =
        serde_json::from_str(r#"{"amount_minor":"-9223372036854775808","currency":"COP"}"#)
            .unwrap();
    assert_eq!(min, Money::new(i64::MIN, Currency::COP));
}

#[test]
fn rejects_non_canonical_json() {
    for bad in [
        r#"{"amount_minor":5,"currency":"COP"}"#,
        r#"{"amount_minor":"+5","currency":"COP"}"#,
        r#"{"amount_minor":"05","currency":"COP"}"#,
        r#"{"amount_minor":"-0","currency":"COP"}"#,
        r#"{"amount_minor":" 5","currency":"COP"}"#,
        r#"{"amount_minor":"","currency":"COP"}"#,
        r#"{"amount_minor":"9223372036854775808","currency":"COP"}"#,
        r#"{"amount_minor":"5","currency":"EUR"}"#,
        r#"{"amount_minor":"5","currency":"cop"}"#,
        r#"{"amount_minor":"5","currency":"COP","x":1}"#,
    ] {
        assert!(serde_json::from_str::<Money>(bad).is_err(), "{bad}");
    }
}

proptest! {
    #[test]
    fn add_matches_i128(a: i64, b: i64) {
        let r = Money::new(a, Currency::COP).checked_add(Money::new(b, Currency::COP));
        if let Ok(s) = i64::try_from(i128::from(a) + i128::from(b)) {
            prop_assert_eq!(r, Ok(Money::new(s, Currency::COP)));
        } else {
            prop_assert_eq!(r, Err(MoneyError::Overflow));
        }
    }

    #[test]
    fn json_round_trip(a: i64) {
        let m = Money::new(a, Currency::USD);
        prop_assert_eq!(
            serde_json::from_str::<Money>(&serde_json::to_string(&m).unwrap()).unwrap(),
            m
        );
    }
}
