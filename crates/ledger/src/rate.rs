use std::{fmt, str::FromStr};

use common::{Currency, Money, MoneyError};
use time::Date;

use crate::text_enum::text_enum;

const DECIMALS: u32 = 8;
const SCALE: i64 = 10_i64.pow(DECIMALS);

text_enum! {
    /// Who published an official rate.
    RateSource {
        /// The government's open data portal, datos.gov.co.
        DatosAbiertos = "datos_abiertos",
        /// The web service of the authority that certifies it.
        Superfinanciera = "superfinanciera",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("not an exchange rate")]
pub struct InvalidRate;

/// How much of one currency a unit of another is worth: positive, exact to
/// eight decimals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateValue(i64);

impl RateValue {
    /// # Errors
    /// Returns [`InvalidRate`] unless `value` is positive.
    pub const fn from_e8(value: i64) -> Result<Self, InvalidRate> {
        if value > 0 {
            Ok(Self(value))
        } else {
            Err(InvalidRate)
        }
    }

    /// The rate at which `base` was exchanged for `quote`, to eight decimals.
    ///
    /// # Errors
    /// Returns [`InvalidRate`] unless both are positive and it fits.
    pub fn between(base: Money, quote: Money) -> Result<Self, InvalidRate> {
        if base.amount_minor() <= 0 || quote.amount_minor() <= 0 {
            return Err(InvalidRate);
        }
        let numerator =
            i128::from(quote.amount_minor()) * i128::from(SCALE) * power(base.currency());
        let denominator = i128::from(base.amount_minor()) * power(quote.currency());
        i64::try_from((numerator + denominator / 2) / denominator)
            .map_err(|_| InvalidRate)
            .and_then(Self::from_e8)
    }

    /// The value times 10^8, as it is stored.
    #[must_use]
    pub const fn as_e8(self) -> i64 {
        self.0
    }
}

/// Minor units in one unit of `currency`.
fn power(currency: Currency) -> i128 {
    10_i128.pow(currency.minor_unit_exponent().into())
}

impl fmt::Display for RateValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = format!("{}.{:08}", self.0 / SCALE, self.0 % SCALE);
        f.write_str(text.trim_end_matches('0').trim_end_matches('.'))
    }
}

/// Reads plain decimals such as `3386.6`. Signs, exponents, separators and
/// digits it could not keep are refused rather than guessed at.
impl FromStr for RateValue {
    type Err = InvalidRate;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (whole, fraction) = text.split_once('.').unwrap_or((text, "0"));
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        if !digits(whole) || !digits(fraction) || fraction.len() > DECIMALS as usize {
            return Err(InvalidRate);
        }
        let whole: i64 = whole.parse().map_err(|_| InvalidRate)?;
        let fraction: i64 = format!("{fraction:0<8}").parse().map_err(|_| InvalidRate)?;
        whole
            .checked_mul(SCALE)
            .and_then(|whole| whole.checked_add(fraction))
            .ok_or(InvalidRate)
            .and_then(Self::from_e8)
    }
}

/// The rate in force on a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rate {
    pub base: Currency,
    pub quote: Currency,
    pub day: Date,
    pub value: RateValue,
}

impl Rate {
    /// `amount` of the base currency in the quote currency, rounded once to
    /// its minor unit, halves away from zero.
    ///
    /// # Errors
    /// Returns [`MoneyError`] when `amount` is in another currency or the
    /// result does not fit.
    pub fn convert(&self, amount: Money) -> Result<Money, MoneyError> {
        if amount.currency() != self.base {
            return Err(MoneyError::CurrencyMismatch {
                left: amount.currency(),
                right: self.base,
            });
        }
        let numerator = (i128::from(amount.amount_minor()) * i128::from(self.value.0))
            .checked_mul(power(self.quote))
            .ok_or(MoneyError::Overflow)?;
        let denominator = i128::from(SCALE) * power(self.base);
        // Division truncates, so half the divisor is added away from zero.
        let rounded = (numerator + numerator.signum() * denominator / 2) / denominator;
        i64::try_from(rounded)
            .map(|minor| Money::new(minor, self.quote))
            .map_err(|_| MoneyError::Overflow)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use time::macros::date;

    use super::*;

    fn dollars(value: &str) -> Rate {
        Rate {
            base: Currency::USD,
            quote: Currency::COP,
            day: date!(2026 - 11 - 16),
            value: value.parse().expect("a rate"),
        }
    }

    #[test]
    fn converts_to_the_cent() {
        for (cents, rate, centavos) in [
            // 123.45 × 3,316.70 = 409,446.615
            (12_345, "3316.7", 40_944_662),
            (-12_345, "3316.7", -40_944_662),
            // 0.01 × 3,450.90 = 34.509
            (1, "3450.9", 3_451),
            // 0.01 × 3,450.49 = 34.5049
            (1, "3450.49", 3_450),
            (0, "3316.7", 0),
            (100, "0.00499999", 0),
            (100, "0.005", 1),
            (100_000_000_000, "4034.66", 403_466_000_000_000),
        ] {
            assert_eq!(
                dollars(rate).convert(Money::new(cents, Currency::USD)),
                Ok(Money::new(centavos, Currency::COP)),
                "{cents} at {rate}"
            );
        }
    }

    #[test]
    fn refuses_what_it_cannot_convert() {
        let rate = dollars("3316.7");
        assert_eq!(
            rate.convert(Money::new(1, Currency::COP)),
            Err(MoneyError::CurrencyMismatch {
                left: Currency::COP,
                right: Currency::USD
            })
        );
        let largest = Rate {
            value: RateValue(i64::MAX),
            ..rate
        };
        for (rate, amount) in [
            (rate, i64::MAX),
            (rate, i64::MIN),
            (largest, i64::MAX),
            (largest, i64::MIN),
        ] {
            assert_eq!(
                rate.convert(Money::new(amount, Currency::USD)),
                Err(MoneyError::Overflow)
            );
        }
    }

    #[test]
    fn reads_only_plain_positive_decimals() {
        for (text, e8) in [
            ("3386.6", 338_660_000_000),
            ("4034.66", 403_466_000_000),
            ("1", 100_000_000),
            ("0.00000001", 1),
        ] {
            assert_eq!(text.parse().map(RateValue::as_e8), Ok(e8), "{text}");
            assert_eq!(RateValue(e8).to_string(), text);
        }
        for text in [
            "",
            ".",
            "5.",
            ".5",
            "0",
            "0.0",
            "-1",
            "+1",
            "3,386.60",
            "3.386,6",
            "3.3E3",
            "NaN",
            " 1",
            "1.123456789",
            "92233720369",
            "99999999999999999999",
        ] {
            assert_eq!(text.parse::<RateValue>(), Err(InvalidRate), "{text}");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

        /// Never off by more than half a minor unit, and the same for a
        /// payment as for a charge.
        #[test]
        fn rounds_to_the_nearest(minor in -1_000_000_000_000..1_000_000_000_000_i64, e8 in 1..900_000_000_000_i64) {
            let rate = Rate { value: RateValue(e8), ..dollars("1") };
            let convert = |minor| rate.convert(Money::new(minor, Currency::USD)).expect("fits").amount_minor();
            let exact = i128::from(minor) * i128::from(e8);
            let off = i128::from(convert(minor)) * i128::from(SCALE) - exact;
            prop_assert!(off.abs() * 2 <= i128::from(SCALE));
            prop_assert_eq!(convert(-minor), -convert(minor));
        }
    }
}
