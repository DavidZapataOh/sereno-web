//! What a person is told about their money, worked out from their ledger each
//! time.

use std::collections::BTreeMap;

use common::{Currency, Money, MoneyError};
use ledger::{
    AccountId, AccountKind, AccountSubtype, BusinessId, CostUnknown, Crossing, DebtCost, LineKind,
    Part, Position, Rate, RateValue, Reported, ResultLine, Results, Share, Standing,
    effective_annual_cost, share_out,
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

/// What the `dollars` of one movement are worth in pesos, each with the
/// official rate of its day: what was given for them when they were exchanged
/// for `pesos`.
fn worth(dollars: &[(Money, Option<i64>)], day: Date, pesos: i64) -> Result<Vec<i64>, StoreError> {
    let amounts: Vec<_> = dollars
        .iter()
        .map(|(each, _)| each.amount_minor())
        .collect();
    if pesos != 0 && amounts.iter().copied().map(i128::from).sum::<i128>() != 0 {
        return Ok(share_out(-pesos, &amounts)?);
    }
    let official = dollars
        .iter()
        .map(|(each, rate)| in_pesos(*each, day, *rate));
    official.map(|each| Ok(each?.amount_minor())).collect()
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
                                 ORDER BY q.currency = p.currency DESC, abs(q.amount_minor) DESC, q.position LIMIT 1))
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
                                 ORDER BY q.currency = p.currency DESC, abs(q.amount_minor) DESC, q.position LIMIT 1))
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
            let mut shares: BTreeMap<_, i64> = BTreeMap::new();
            let mut pesos = 0;
            for row in &in_cop {
                add(&mut pesos, Money::new(row.amount, PESOS))?;
                add(
                    shares.entry(row.of).or_default(),
                    Money::new(row.amount, PESOS),
                )?;
            }
            let dollars = foreign.iter().map(|row| {
                let currency = row.currency.parse().map_err(decode)?;
                Ok((Money::new(row.amount, currency), row.value_e8))
            });
            let dollars = dollars.collect::<Result<Vec<_>, StoreError>>()?;
            let values = worth(&dollars, movement[0].day, pesos)?;
            for (row, value) in foreign.iter().zip(values) {
                add(shares.entry(row.of).or_default(), Money::new(value, PESOS))?;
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

    /// What banks and card issuers saw from `from` to `until`, both included.
    /// Not what was in an account when it was opened in the ledger, nor what
    /// was reversed.
    pub async fn reported(
        &mut self,
        from: Date,
        until: Date,
        known: i64,
    ) -> Result<Reported, StoreError> {
        let rows = query!(
            r#"SELECT p.sequence, p.value_date, p.category, p.currency, p.amount_minor, r.value_e8 AS "value_e8?",
                      a.subtype, CASE WHEN a.subtype = 'unclassified' THEN
                        (SELECT oa.subtype FROM posting u
                         JOIN account ua ON ua.user_id = u.user_id AND ua.id = u.account_id AND ua.subtype = 'unclassified'
                         JOIN posting o ON o.user_id = u.user_id AND o.sequence = u.sequence AND o.currency = u.currency
                         JOIN account oa ON oa.user_id = o.user_id AND oa.id = o.account_id AND oa.subtype = ANY($6)
                         WHERE u.user_id = p.user_id AND u.sequence = half.other_side) END AS settled_with
               FROM ledger_transaction t
               JOIN posting p ON p.user_id = t.user_id AND p.sequence = t.sequence
               JOIN account a ON a.user_id = p.user_id AND a.id = p.account_id AND a.kind <> 'memo'
               LEFT JOIN classification half ON half.user_id = t.user_id AND half.about = t.sequence AND half.sequence <= $4
                 AND NOT EXISTS (SELECT FROM ledger_transaction undo
                                 WHERE undo.user_id = half.user_id AND undo.reverses = half.sequence AND undo.sequence <= $4)
               LEFT JOIN exchange_rate r ON r.base = p.currency AND r.quote = $5 AND r.day = p.value_date
               WHERE t.user_id = $1 AND t.sequence <= $4 AND t.kind <> 'reversal'
                 AND NOT EXISTS (SELECT FROM ledger_transaction undo
                                 WHERE undo.user_id = t.user_id AND undo.reverses = t.sequence AND undo.sequence <= $4)
                 AND t.sequence IN (
                   SELECT seen.sequence FROM account sa
                   JOIN posting seen ON seen.user_id = sa.user_id AND seen.account_id = sa.id AND seen.currency = sa.currency
                     AND seen.value_date BETWEEN $2 AND $3
                     AND CASE WHEN sa.subtype = 'credit_card' THEN seen.amount_minor < 0 ELSE seen.amount_minor > 0 END
                   WHERE sa.user_id = $1 AND sa.subtype IN ('bank_deposit', 'usd_wallet', 'credit_card'))
               ORDER BY p.sequence, p.position"#,
            self.user.as_uuid(),
            from,
            until,
            known,
            PESOS.to_string(),
            &AccountSubtype::OWN.map(|subtype| subtype.as_str().to_owned()),
        )
        .fetch_all(&mut *self.tx)
        .await?;
        let mut reported = Reported::default();
        for movement in rows.chunk_by(|one, other| one.sequence == other.sequence) {
            let parts = movement
                .iter()
                .map(|row| {
                    Ok(Part {
                        account: row.subtype.parse().map_err(decode)?,
                        settled_with: row
                            .settled_with
                            .as_deref()
                            .map(str::parse)
                            .transpose()
                            .map_err(decode)?,
                        category: row.category.clone(),
                        amount: Money::new(row.amount_minor, row.currency.parse().map_err(decode)?),
                    })
                })
                .collect::<Result<Vec<_>, StoreError>>()?;
            let rate = movement.iter().find_map(|row| row.value_e8);
            reported.count(&parts, |amount| {
                in_pesos(amount, movement[0].value_date, rate)
            })?;
        }
        Ok(reported)
    }

    /// What the debt in `account` cost until `day`, that day included. What is in one of the
    /// categories of `costs` is the price of the debt, such as interest, or
    /// part of it forgiven; anything else is something it paid for. Only what
    /// was recorded in one movement with the debt counts.
    pub async fn debt_cost(
        &mut self,
        account: AccountId,
        costs: &[String],
        day: Date,
        known: i64,
    ) -> Result<DebtCost, StoreError> {
        let moved = query!(
            r#"SELECT t.value_date, d.amount AS "debt!", da.subtype, bool_or(a.subtype = 'opening_balance') AS "opened!",
                      count(DISTINCT p.account_id) FILTER (WHERE a.kind = 'liability') > 1 AS "with_another!",
                      coalesce(bool_or(p.currency <> da.currency) FILTER (WHERE c.is), false) AS "elsewhere!",
                      coalesce(sum(p.amount_minor) FILTER (WHERE c.is), 0)::bigint AS "cost!"
               FROM account da
               JOIN LATERAL (SELECT sequence, sum(amount_minor)::bigint AS amount FROM posting
                             WHERE user_id = da.user_id AND account_id = da.id AND currency = da.currency
                               AND value_date <= $4 AND sequence <= $5
                             GROUP BY sequence) d ON true
               JOIN ledger_transaction t ON t.user_id = da.user_id AND t.sequence = d.sequence AND t.kind <> 'reversal'
               JOIN posting p ON p.user_id = t.user_id AND p.sequence = t.sequence
               JOIN account a ON a.user_id = p.user_id AND a.id = p.account_id
               CROSS JOIN LATERAL (SELECT a.kind IN ('income', 'expense') AND p.category = ANY($3) AS is) c
               WHERE da.user_id = $1 AND da.id = $2 AND da.kind = 'liability'
                 AND NOT EXISTS (SELECT FROM ledger_transaction undo
                                 WHERE undo.user_id = t.user_id AND undo.reverses = t.sequence AND undo.sequence <= $5)
               GROUP BY t.sequence, t.value_date, d.amount, da.subtype
               ORDER BY t.value_date, t.sequence"#,
            self.user.as_uuid(),
            account.as_uuid(),
            costs,
            day,
            known,
        )
        .fetch_all(&mut *self.tx)
        .await?;
        // Too much paid to a card is still theirs, and is no part of the debt.
        // To a lender, it is a cost nobody recorded.
        let is_card = moved
            .first()
            .is_some_and(|row| row.subtype == AccountSubtype::CreditCard.as_str());
        let mut balance = 0_i64;
        let mut debt = 0_i64;
        let mut flows = Vec::with_capacity(moved.len() + 1);
        for row in &moved {
            balance = balance.checked_add(row.debt).ok_or(MoneyError::Overflow)?;
            let now = if is_card { balance.min(0) } else { balance };
            // What they received or paid is all that is not the debt growing.
            let grown = now
                .checked_sub(debt)
                .and_then(|grown| grown.checked_add(row.cost));
            let received = grown
                .and_then(i64::checked_neg)
                .ok_or(MoneyError::Overflow)?;
            flows.push((row.value_date, received));
            debt = now;
        }
        let unknown = if flows.iter().all(|(_, amount)| *amount == 0) {
            CostUnknown::NothingMoved
        } else if moved.iter().any(|row| row.elsewhere) {
            CostUnknown::OtherCurrency
        } else if moved.iter().any(|row| row.with_another && row.cost != 0) {
            CostUnknown::SharedCost
        } else if moved.iter().all(|row| row.cost == 0) && debt <= 0 {
            CostUnknown::NoCostRecorded
        } else {
            let standing = match debt.signum() {
                -1 => Standing::Owed,
                0 => Standing::PaidOff,
                _ => Standing::PaidBeyondRecorded,
            };
            if standing == Standing::Owed {
                flows.push((day, debt));
            }
            match effective_annual_cost(&flows) {
                Some(annual_e8) => {
                    return Ok(DebtCost::Rate {
                        annual_e8,
                        standing,
                        from_start: !moved.iter().any(|row| row.opened),
                    });
                }
                None => CostUnknown::OutOfReach,
            }
        };
        Ok(DebtCost::Unknown(unknown))
    }
}
