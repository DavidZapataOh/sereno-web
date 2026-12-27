//! What a person is told about their money, worked out from their ledger each
//! time.

use std::collections::BTreeMap;

use common::{Currency, Money, MoneyError};
use ledger::{
    AccountKind, AccountSubtype, BusinessId, Crossing, LineKind, Position, Rate, RateValue,
    ResultLine, Results, Share,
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
            let counts = matches!(
                subtype.kind(),
                AccountKind::Asset | AccountKind::Liability | AccountKind::Memo
            );
            if counts && balance.amount_minor() != 0 {
                balances.push((subtype, in_pesos(balance, day, rate)?));
            }
        }
        Ok(Position::of(balances)?)
    }

    /// What each business, and the person apart from them, earned and spent
    /// from `from` to `until`, both included. What is unclassified is of whoever
    /// has the account that moved, unless it says another.
    pub async fn results(
        &mut self,
        from: Date,
        until: Date,
        known: i64,
    ) -> Result<Results, StoreError> {
        let rows = query!(
            r#"SELECT CASE WHEN a.subtype = 'unclassified' THEN coalesce(p.business_id, (SELECT qa.business_id FROM posting q JOIN account qa ON qa.user_id = q.user_id AND qa.id = q.account_id
                                 WHERE q.user_id = p.user_id AND q.sequence = p.sequence AND qa.kind IN ('asset', 'liability')
                                 ORDER BY abs(q.amount_minor) DESC, q.position LIMIT 1))
                           ELSE p.business_id END AS business_id, a.kind AS "kind!", p.category, p.currency, p.amount_minor > 0 AS "debit!",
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
                      OR a.subtype = 'unclassified'
                         AND NOT EXISTS (SELECT FROM classification c WHERE c.user_id = t.user_id AND c.sequence = t.sequence)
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
    /// back, from `from` to `until`, both included. In each movement it is
    /// what one had less of without having spent it, or more without having
    /// earned it: moved between their accounts, on the day it left, or paid
    /// or charged by one for the other.
    pub async fn crossings(
        &mut self,
        from: Date,
        until: Date,
        known: i64,
    ) -> Result<Vec<Crossing>, StoreError> {
        // A transfer is one movement of two transactions, and what was
        // unclassified in them no longer counts.
        let rows = query!(
            r#"WITH standing AS (
                 SELECT t.sequence, t.value_date FROM ledger_transaction t
                 WHERE t.user_id = $1 AND t.sequence <= $4 AND t.kind <> 'reversal'
                   AND NOT EXISTS (SELECT FROM ledger_transaction undo
                                   WHERE undo.user_id = t.user_id AND undo.reverses = t.sequence AND undo.sequence <= $4)
               ), half AS (
                 SELECT c.about, c.other_side FROM classification c JOIN standing USING (sequence) WHERE c.user_id = $1
               ), movement AS (
                 SELECT s.sequence, s.sequence AS first, s.value_date AS day, false AS settled FROM standing s
                 WHERE s.value_date BETWEEN $2 AND $3
                   AND NOT EXISTS (SELECT FROM half WHERE half.about = s.sequence)
                 UNION ALL
                 SELECT side.sequence, half.about, s.value_date, true FROM half
                 JOIN standing s ON s.sequence = half.about AND s.value_date BETWEEN $2 AND $3
                 CROSS JOIN LATERAL (VALUES (half.about), (half.other_side)) side (sequence)
                 WHERE EXISTS (SELECT FROM posting p JOIN account a ON a.user_id = p.user_id AND a.id = p.account_id
                               WHERE p.user_id = $1 AND p.sequence = half.about AND a.subtype = ANY($6) AND p.amount_minor < 0)
               )
               SELECT share.first AS "first!", share.day AS "day!", share.of, share.currency AS "currency!",
                      share.amount AS "amount!", r.value_e8 AS "value_e8?"
               FROM (
                 SELECT m.first, m.day, p.currency, sum(p.amount_minor)::bigint AS amount,
                        CASE WHEN a.kind IN ('asset', 'liability') THEN a.business_id
                             WHEN a.kind = 'equity' THEN coalesce(p.business_id, (SELECT qa.business_id FROM posting q JOIN account qa ON qa.user_id = q.user_id AND qa.id = q.account_id
                                 WHERE q.user_id = p.user_id AND q.sequence = p.sequence AND qa.kind IN ('asset', 'liability')
                                 ORDER BY abs(q.amount_minor) DESC, q.position LIMIT 1))
                             ELSE p.business_id END AS of
                 FROM movement m
                 JOIN posting p ON p.user_id = $1 AND p.sequence = m.sequence
                 JOIN account a ON a.user_id = p.user_id AND a.id = p.account_id
                 WHERE a.kind <> 'memo' AND a.subtype NOT IN ('fx_trading', 'internal_transfer_clearing')
                   AND NOT (m.settled AND a.subtype = 'unclassified')
                 GROUP BY m.first, m.day, p.currency, of
                 HAVING sum(p.amount_minor) <> 0
               ) share
               LEFT JOIN exchange_rate r ON r.base = share.currency AND r.quote = $5 AND r.day = share.day
               ORDER BY share.first, share.of"#,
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
        for movement in rows.chunk_by(|one, other| one.first == other.first) {
            if movement.iter().all(|row| row.of == movement[0].of) {
                continue;
            }
            let (in_cop, foreign): (Vec<_>, Vec<_>) = movement
                .iter()
                .partition(|row| row.currency == PESOS.to_string());
            let mut pesos = 0;
            for row in &in_cop {
                add(&mut pesos, Money::new(row.amount, PESOS))?;
            }
            let mut shares: BTreeMap<_, i64> = BTreeMap::new();
            for row in movement {
                let currency = row.currency.parse().map_err(decode)?;
                // Dollars exchanged are worth what was given for them.
                let amount = if currency != PESOS && foreign.len() == 1 && pesos != 0 {
                    Money::new(-pesos, PESOS)
                } else {
                    in_pesos(Money::new(row.amount, currency), row.day, row.value_e8)?
                };
                add(shares.entry(row.of).or_default(), amount)?;
            }
            let shares: Vec<_> = shares
                .into_iter()
                .map(|(of, amount)| Share {
                    of: of.map(BusinessId::from_uuid),
                    amount: Money::new(amount, PESOS),
                })
                .collect();
            for crossing in Crossing::between(&shares)? {
                let total = totals.entry((crossing.from, crossing.to)).or_default();
                add(total, crossing.amount)?;
            }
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
