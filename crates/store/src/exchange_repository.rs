//! A person's dollars, worked out from their ledger and the
//! official rates each time it is asked for: a movement recorded late changes
//! every lot after it.

use common::{Currency, Money};
use ledger::{AccountSubtype, Conversion, Holding, LotMethod, Movement, Rate, RateValue};
use sqlx::query;
use time::Date;

use crate::repository::{StoreError, UnitOfWork, decode};

#[allow(clippy::missing_errors_doc)] // The same for all: see `UnitOfWork`.
impl UnitOfWork {
    /// The person's dollars at the end of `until`, what had left and the
    /// exchange difference each time, in pesos. Counts only transactions
    /// numbered up to `known`. A reversed one never happened, whatever the
    /// day of its reversal. Dollars that pay a card leave when they leave the
    /// account, not when the card receives them.
    ///
    /// # Errors
    /// [`StoreError::RateMissing`] with the first day that has a movement and
    /// no official rate yet.
    pub async fn holding(
        &mut self,
        until: Date,
        known: i64,
        method: LotMethod,
    ) -> Result<Holding, StoreError> {
        let (currency, quote) = (Currency::USD, Currency::COP);
        let movements = query!(
            r#"SELECT t.sequence, t.value_date, t.kind = 'opening_balance' AS "opening!",
                      sum(p.amount_minor)::bigint AS "amount!", r.value_e8 AS "value_e8?"
               FROM posting p
               JOIN account a ON a.user_id = p.user_id AND a.id = p.account_id
               LEFT JOIN classification c ON c.user_id = p.user_id AND c.sequence = p.sequence
               JOIN ledger_transaction t ON t.user_id = p.user_id AND t.sequence = coalesce(c.about, p.sequence)
               LEFT JOIN exchange_rate r ON r.base = $2 AND r.quote = $3 AND r.day = t.value_date
               WHERE p.user_id = $1 AND p.currency = $2 AND p.value_date <= $4 AND p.sequence <= $5
                 AND a.subtype = ANY($6) AND t.kind <> 'reversal'
                 AND NOT EXISTS (SELECT FROM posting q JOIN account qa ON qa.user_id = q.user_id AND qa.id = q.account_id
                                 WHERE q.user_id = c.user_id AND q.sequence IN (c.about, c.other_side)
                                   AND qa.subtype = 'credit_card')
                 AND NOT EXISTS (SELECT FROM ledger_transaction undo
                                 WHERE undo.user_id = p.user_id AND undo.reverses IN (t.sequence, p.sequence)
                                   AND undo.sequence <= $5)
               GROUP BY t.sequence, t.value_date, t.kind, r.value_e8
               HAVING sum(p.amount_minor) <> 0
               ORDER BY t.value_date"#,
            self.user.as_uuid(),
            currency.to_string(),
            quote.to_string(),
            until,
            known,
            &AccountSubtype::MONEY.map(|subtype| subtype.as_str().to_owned()),
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(|row| {
            let day = row.value_date;
            let value = row.value_e8.ok_or(StoreError::RateMissing { day })?;
            Ok(Movement {
                sequence: row.sequence,
                amount: Money::new(row.amount, currency),
                rate: Rate {
                    base: currency,
                    quote,
                    day,
                    value: RateValue::from_e8(value).map_err(decode)?,
                },
                opening: row.opening,
            })
        })
        .collect::<Result<_, StoreError>>()?;
        Ok(Holding::follow(currency, quote, movements, method)?)
    }

    /// The person's conversions between pesos and another currency from
    /// `from` to `until`, both included, among the transactions numbered up to
    /// `known`, in order. Reversed ones are left out.
    pub async fn conversions(
        &mut self,
        from: Date,
        until: Date,
        known: i64,
    ) -> Result<Vec<Conversion>, StoreError> {
        query!(
            r#"SELECT sequence, value_date, sold_currency AS "sold_currency!", sold_minor AS "sold_minor!",
                      bought_currency AS "bought_currency!", bought_minor AS "bought_minor!",
                      r.base AS "base?", r.quote AS "quote?", r.value_e8 AS "value_e8?"
               FROM (SELECT t.sequence, t.value_date,
                            min(p.currency) FILTER (WHERE p.amount_minor > 0) AS sold_currency,
                            sum(p.amount_minor) FILTER (WHERE p.amount_minor > 0)::bigint AS sold_minor,
                            min(p.currency) FILTER (WHERE p.amount_minor < 0) AS bought_currency,
                            -sum(p.amount_minor) FILTER (WHERE p.amount_minor < 0)::bigint AS bought_minor
                     FROM posting p
                     JOIN account a ON a.user_id = p.user_id AND a.id = p.account_id
                     JOIN ledger_transaction t ON t.user_id = p.user_id AND t.sequence = p.sequence
                     WHERE p.user_id = $1 AND p.value_date BETWEEN $2 AND $3 AND p.sequence <= $4
                       AND a.subtype = 'fx_trading' AND t.kind = 'fx_conversion'
                       AND NOT EXISTS (SELECT FROM ledger_transaction undo
                                       WHERE undo.user_id = t.user_id AND undo.reverses = t.sequence AND undo.sequence <= $4)
                     GROUP BY t.sequence, t.value_date
                     HAVING count(DISTINCT p.currency) = 2) AS conversion
               LEFT JOIN exchange_rate r ON r.day = value_date AND r.quote = 'COP'
                 AND r.base = CASE sold_currency WHEN 'COP' THEN bought_currency ELSE sold_currency END
               ORDER BY value_date, sequence"#,
            self.user.as_uuid(),
            from,
            until,
            known,
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(|row| {
            let official = match (row.base, row.quote, row.value_e8) {
                (Some(base), Some(quote), Some(value)) => Some(Rate {
                    base: base.parse().map_err(decode)?,
                    quote: quote.parse().map_err(decode)?,
                    day: row.value_date,
                    value: RateValue::from_e8(value).map_err(decode)?,
                }),
                _ => None,
            };
            Ok(Conversion {
                sequence: row.sequence,
                day: row.value_date,
                sold: Money::new(row.sold_minor, row.sold_currency.parse().map_err(decode)?),
                bought: Money::new(row.bought_minor, row.bought_currency.parse().map_err(decode)?),
                official,
            })
        })
        .collect()
    }
}
