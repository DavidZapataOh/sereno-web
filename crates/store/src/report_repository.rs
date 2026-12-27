//! What a person is told about their money, worked out from their ledger each
//! time.

use std::collections::BTreeMap;

use common::{Currency, Money, MoneyError};
use ledger::{
    AccountSubtype, BusinessId, Crossing, LineKind, Position, Rate, RateValue, ResultLine, Results,
};
use sqlx::{query, query_scalar};
use time::Date;

use crate::repository::{StoreError, UnitOfWork, decode};

const PESOS: Currency = Currency::COP;

/// `amount` in pesos, at the official rate of `day` when it is in another
/// currency.
fn in_pesos(amount: Money, day: Date, value: Option<i64>) -> Result<Money, StoreError> {
    if amount.currency() == PESOS {
        return Ok(amount);
    }
    let value = value.ok_or(StoreError::RateMissing { day })?;
    let rate = Rate {
        base: amount.currency(),
        quote: PESOS,
        day,
        value: RateValue::from_e8(value).map_err(decode)?,
    };
    Ok(rate.convert(amount)?)
}

fn add(total: &mut i64, amount: Money) -> Result<(), StoreError> {
    let sum = total.checked_add(amount.amount_minor());
    *total = sum.ok_or(MoneyError::Overflow)?;
    Ok(())
}

/// For all of them: counts only transactions numbered up to `known`, and fails
/// with [`StoreError::RateMissing`] when a day it needs has no official rate.
#[allow(clippy::missing_errors_doc)] // See `UnitOfWork` too.
impl UnitOfWork {
    /// What the person has and owes at the end of `day`, dollars at the
    /// official rate of that day.
    pub async fn position(&mut self, day: Date, known: i64) -> Result<Position, StoreError> {
        let accounts = self.accounts().await?;
        let subtypes: BTreeMap<_, _> = accounts
            .iter()
            .map(|account| (account.id, account.subtype))
            .collect();
        let rate = query_scalar!(
            "SELECT value_e8 FROM exchange_rate WHERE base = $1 AND quote = $2 AND day = $3",
            Currency::USD.to_string(),
            PESOS.to_string(),
            day,
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        let mut balances = Vec::new();
        for (account, balance) in self.balances(day, known).await? {
            let subtype = subtypes[&account];
            if balance.amount_minor() != 0 {
                balances.push((subtype, in_pesos(balance, day, rate)?));
            }
        }
        Ok(Position::of(balances)?)
    }

    /// What each business, and the person apart from them, earned and spent
    /// from `from` to `until`, both included.
    pub async fn results(
        &mut self,
        from: Date,
        until: Date,
        known: i64,
    ) -> Result<Results, StoreError> {
        let rows = query!(
            r#"SELECT p.business_id, a.kind AS "kind!", p.category, p.currency, p.amount_minor > 0 AS "debit!",
                      CASE WHEN p.currency <> $5 THEN p.sequence END AS sequence,
                      min(p.value_date) AS "day!", min(r.value_e8) AS value_e8, sum(p.amount_minor)::bigint AS "amount!"
               FROM account a
               JOIN posting p ON p.user_id = a.user_id AND p.account_id = a.id AND p.currency = a.currency
               JOIN ledger_transaction t ON t.user_id = p.user_id AND t.sequence = p.sequence
               LEFT JOIN exchange_rate r ON r.base = p.currency AND r.quote = $5 AND r.day = p.value_date
               WHERE a.user_id = $1 AND p.value_date BETWEEN $2 AND $3 AND p.sequence <= $4 AND t.kind <> 'reversal'
                 AND NOT EXISTS (SELECT FROM ledger_transaction undo
                                 WHERE undo.user_id = t.user_id AND undo.reverses = t.sequence AND undo.sequence <= $4)
                 AND (a.kind IN ('income', 'expense')
                      OR a.subtype = 'unclassified' AND t.kind = 'standard'
                         AND NOT EXISTS (SELECT FROM classification c
                                         WHERE c.user_id = t.user_id AND c.about = t.sequence AND c.sequence <= $4
                                           AND NOT EXISTS (SELECT FROM ledger_transaction undo
                                                           WHERE undo.user_id = c.user_id AND undo.reverses = c.sequence
                                                             AND undo.sequence <= $4)))
               GROUP BY 1, 2, 3, 4, 5, 6"#,
            self.user.as_uuid(),
            from,
            until,
            known,
            PESOS.to_string(),
        )
        .fetch_all(&mut *self.tx)
        .await?;
        let mut totals: BTreeMap<_, i64> = BTreeMap::new();
        for row in rows {
            let currency = row.currency.parse().map_err(decode)?;
            let amount = in_pesos(Money::new(row.amount, currency), row.day, row.value_e8)?;
            let (kind, amount) = match (row.kind.as_str(), row.debit) {
                ("income", _) => (LineKind::Income, amount.checked_neg()?),
                ("expense", _) => (LineKind::Expense, amount),
                (_, false) => (LineKind::UnclassifiedIn, amount.checked_neg()?),
                (_, true) => (LineKind::UnclassifiedOut, amount),
            };
            let business = row.business_id.map(BusinessId::from_uuid);
            add(
                totals.entry((business, kind, row.category)).or_default(),
                amount,
            )?;
        }
        let lines = totals
            .into_iter()
            .map(|((business, kind, category), amount_minor)| ResultLine {
                business,
                kind,
                category,
                amount_minor,
            })
            .collect();
        Ok(Results { lines })
    }

    /// What went from a business to the person or to another business, and
    /// back, from `from` to `until`, both included: moved between their
    /// accounts, on the day it left, or paid by one for the other. An expense
    /// that both paid is left out: whose part is whose is not known.
    pub async fn crossings(
        &mut self,
        from: Date,
        until: Date,
        known: i64,
    ) -> Result<Vec<Crossing>, StoreError> {
        let rows = query!(
            r#"SELECT crossed."from", crossed."to", crossed.value_date AS "day!", crossed.currency AS "currency!",
                      crossed.amount AS "amount!", r.value_e8 AS "value_e8?"
               FROM (
                 SELECT ga.business_id AS "from", ca.business_id AS "to", gone.sequence, gone.value_date, gone.currency,
                        -gone.amount_minor AS amount
                 FROM account ga
                 JOIN posting gone ON gone.user_id = ga.user_id AND gone.account_id = ga.id AND gone.currency = ga.currency
                   AND gone.value_date BETWEEN $2 AND $3 AND gone.amount_minor < 0
                 JOIN ledger_transaction t ON t.user_id = gone.user_id AND t.sequence = gone.sequence
                 LEFT JOIN classification c ON c.user_id = gone.user_id AND c.about = gone.sequence AND c.sequence <= $4
                   AND NOT EXISTS (SELECT FROM ledger_transaction undo
                                   WHERE undo.user_id = c.user_id AND undo.reverses = c.sequence AND undo.sequence <= $4)
                 JOIN posting came ON came.user_id = gone.user_id AND came.amount_minor > 0
                   AND came.sequence = CASE WHEN t.kind IN ('internal_transfer', 'fx_conversion') THEN t.sequence ELSE c.other_side END
                 JOIN account ca ON ca.user_id = came.user_id AND ca.id = came.account_id AND ca.subtype = ANY($6)
                 WHERE ga.user_id = $1 AND ga.subtype = ANY($6)
                 UNION ALL
                 SELECT payer.business_id, e.business_id, e.sequence, e.value_date, e.currency, e.amount_minor
                 FROM account ea
                 JOIN posting e ON e.user_id = ea.user_id AND e.account_id = ea.id AND e.currency = ea.currency
                   AND e.value_date BETWEEN $2 AND $3
                 JOIN LATERAL (SELECT (array_agg(a.business_id))[1] AS business_id
                               FROM posting p JOIN account a ON a.user_id = p.user_id AND a.id = p.account_id
                               WHERE p.user_id = e.user_id AND p.sequence = e.sequence AND a.subtype = ANY($6)
                               HAVING count(*) > 0 AND count(DISTINCT coalesce(a.business_id::text, '')) = 1) payer ON true
                 WHERE ea.user_id = $1 AND ea.kind = 'expense'
               ) crossed
               JOIN ledger_transaction t ON t.user_id = $1 AND t.sequence = crossed.sequence AND t.kind <> 'reversal'
               LEFT JOIN exchange_rate r ON r.base = crossed.currency AND r.quote = $5 AND r.day = crossed.value_date
               WHERE crossed."from" IS DISTINCT FROM crossed."to" AND crossed.sequence <= $4
                 AND NOT EXISTS (SELECT FROM ledger_transaction undo
                                 WHERE undo.user_id = $1 AND undo.reverses = t.sequence AND undo.sequence <= $4)"#,
            self.user.as_uuid(),
            from,
            until,
            known,
            PESOS.to_string(),
            &AccountSubtype::OWN.map(|subtype| subtype.as_str().to_owned()),
        )
        .fetch_all(&mut *self.tx)
        .await?;
        let mut totals: BTreeMap<_, i64> = BTreeMap::new();
        for row in rows {
            let currency = row.currency.parse().map_err(decode)?;
            let amount = in_pesos(Money::new(row.amount, currency), row.day, row.value_e8)?;
            let [from, to] = [row.from, row.to].map(|id| id.map(BusinessId::from_uuid));
            add(totals.entry((from, to)).or_default(), amount)?;
        }
        Ok(totals
            .into_iter()
            .map(|((from, to), amount)| Crossing {
                from,
                to,
                amount: Money::new(amount, PESOS),
            })
            .collect())
    }
}
