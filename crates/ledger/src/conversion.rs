use common::{Currency, Money, MoneyError};
use time::Date;

use crate::{
    Account, InvalidRate, Posting, Rate, RateValue, TransactionDraft, TransactionId,
    TransactionKind,
};

/// Money of one currency exchanged for another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Conversion {
    pub sequence: i64,
    pub day: Date,
    pub sold: Money,
    pub bought: Money,
    /// The official rate of the day; `None` when it is not known yet.
    pub official: Option<Rate>,
}

impl Conversion {
    /// The rate the person got: what one unit of `base` was exchanged for,
    /// whether they sold it or bought it.
    ///
    /// # Errors
    /// Returns [`InvalidRate`] when `base` was not exchanged or the amounts
    /// make no rate.
    pub fn rate(&self, base: Currency) -> Result<RateValue, InvalidRate> {
        if self.sold.currency() == base {
            RateValue::between(self.sold, self.bought)
        } else if self.bought.currency() == base {
            RateValue::between(self.bought, self.sold)
        } else {
            Err(InvalidRate)
        }
    }

    /// How much less the person got than at the official rate, in its quote
    /// currency. Negative when they got more. A fee posted apart is not in it.
    ///
    /// # Errors
    /// Returns [`MoneyError`] when an amount does not fit.
    pub fn spread(&self) -> Result<Option<Money>, MoneyError> {
        self.official
            .map(|official| {
                if self.sold.currency() == official.base {
                    official
                        .convert(self.sold)?
                        .checked_add(self.bought.checked_neg()?)
                } else {
                    self.sold
                        .checked_add(official.convert(self.bought)?.checked_neg()?)
                }
            })
            .transpose()
    }
}

/// One side of a conversion: the person's account, the `fx_trading` account
/// of its currency and how much, in positive.
#[derive(Debug, Clone, Copy)]
pub struct ConversionSide<'a> {
    pub account: &'a Account,
    pub trading: &'a Account,
    pub amount_minor: i64,
}

impl TransactionDraft {
    /// Exchanges `sold` for `bought`. The trading accounts take one and give
    /// the other, so each currency sums zero. A fee goes in more postings.
    #[must_use]
    pub fn conversion(
        id: TransactionId,
        value_date: Date,
        sold: ConversionSide<'_>,
        bought: ConversionSide<'_>,
    ) -> Self {
        Self {
            id,
            kind: TransactionKind::FxConversion,
            value_date,
            sealed: None,
            postings: vec![
                Posting::new(sold.account, -sold.amount_minor),
                Posting::new(sold.trading, sold.amount_minor),
                Posting::new(bought.account, bought.amount_minor),
                Posting::new(bought.trading, -bought.amount_minor),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;

    fn conversion(sold: Money, bought: Money, official: Option<&str>) -> Conversion {
        let day = date!(2026 - 11 - 16);
        Conversion {
            sequence: 1,
            day,
            sold,
            bought,
            official: official.map(|value| Rate {
                base: Currency::USD,
                quote: Currency::COP,
                day,
                value: value.parse().expect("a rate"),
            }),
        }
    }

    #[test]
    fn tells_the_rate_the_person_got_from_what_it_cost_them() {
        let dollars = Money::new(10_000, Currency::USD);
        let pesos = Money::new(33_000_000, Currency::COP);
        for (sold, bought, cost) in [(dollars, pesos, 167_000), (pesos, dollars, -167_000)] {
            let conversion = conversion(sold, bought, Some("3316.7"));
            assert_eq!(
                conversion.rate(Currency::USD).map(|rate| rate.to_string()),
                Ok("3300".into())
            );
            assert_eq!(
                conversion.spread(),
                Ok(Some(Money::new(cost, Currency::COP)))
            );
        }
        assert_eq!(conversion(dollars, pesos, None).spread(), Ok(None));
    }

    #[test]
    fn a_rate_needs_the_currency_and_an_amount_on_each_side() {
        let dollars = Money::new(1, Currency::USD);
        let pesos = |minor| Money::new(minor, Currency::COP);
        let rate = |sold, bought| conversion(sold, bought, None).rate(Currency::USD);
        assert_eq!(rate(pesos(1), pesos(1)), Err(InvalidRate));
        assert_eq!(rate(dollars, pesos(0)), Err(InvalidRate));
        assert_eq!(
            rate(Money::new(0, Currency::USD), pesos(1)),
            Err(InvalidRate)
        );
        assert_eq!(rate(dollars, pesos(i64::MAX)), Err(InvalidRate));
    }
}
