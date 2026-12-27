//! Turns what left one of a person's accounts and came into another into a
//! transfer, which is neither spending nor income.

use std::collections::{BTreeMap, BTreeSet};

use common::{Currency, Money};
use ledger::{
    Account, AccountId, AccountSubtype, Leg, OtherSide, Posting, Rate, RateValue, Rejected,
    TransactionDraft, TransactionId, TransactionKind, Transfer, doubtful_transfers, find_transfers,
};
use sqlx::{query, query_scalar};
use time::Date;

use crate::{
    NewAccount,
    repository::{StoreError, UnitOfWork, decode},
};

/// A leg that may be in a transfer, and the account that holds it until then.
struct Candidate {
    leg: Leg,
    unclassified: AccountId,
    /// The other half, when a rule already recorded the two as a transfer.
    recorded_with: Option<i64>,
}

impl std::ops::Deref for Candidate {
    type Target = Leg;

    fn deref(&self) -> &Leg {
        &self.leg
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DecidedBy {
    Rule,
    Person,
}

impl DecidedBy {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Rule => "rule",
            Self::Person => "person",
        }
    }
}

#[allow(clippy::missing_errors_doc)] // The same for all: see `UnitOfWork`.
impl UnitOfWork {
    /// Adds a number, phone or key by which sources name `account`, by its
    /// fingerprint. Several accounts may have the same: a phone names every
    /// wallet opened with it.
    pub async fn identify_account(
        &mut self,
        account: AccountId,
        identifier_hmac: [u8; 32],
    ) -> Result<(), StoreError> {
        query!(
            "INSERT INTO account_identifier (user_id, identifier_hmac, account_id) VALUES ($1, $2, $3) \
             ON CONFLICT (user_id, identifier_hmac, account_id) DO UPDATE SET removed_at = NULL",
            self.user.as_uuid(),
            &identifier_hmac[..],
            account.as_uuid(),
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Takes back what [`Self::identify_account`] added by mistake. Transfers
    /// already recorded stay until they are rejected.
    pub async fn forget_identifier(
        &mut self,
        account: AccountId,
        identifier_hmac: [u8; 32],
    ) -> Result<(), StoreError> {
        query!(
            "UPDATE account_identifier SET removed_at = now() \
             WHERE user_id = $1 AND identifier_hmac = $2 AND account_id = $3 AND removed_at IS NULL",
            self.user.as_uuid(),
            &identifier_hmac[..],
            account.as_uuid(),
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Records the transfers that are certain among what is unclassified, and
    /// returns those to ask the person about. Among them are transfers it
    /// recorded before, when something read since may be their other half.
    /// Run it after recording a source or identifying an account.
    pub async fn settle_transfers(&mut self) -> Result<Vec<Transfer>, StoreError> {
        self.lock_ledger().await?;
        let (legs, recorded): (Vec<_>, Vec<_>) = self
            .legs()
            .await?
            .into_iter()
            .partition(|leg| leg.recorded_with.is_none());
        let rejected = self.rejected().await?;
        let rates = self.rates_for(legs.iter().chain(&recorded)).await?;
        let only: Vec<_> = legs.iter().map(|each| each.leg.clone()).collect();
        let (certain, mut ask): (Vec<_>, Vec<_>) = find_transfers(&only, &rates, &rejected)
            .into_iter()
            .partition(|transfer| transfer.certain);
        for transfer in &certain {
            self.classify_transfer(&legs, transfer.left, transfer.arrived, DecidedBy::Rule)
                .await?;
        }
        let settled: BTreeSet<_> = certain
            .iter()
            .flat_map(|transfer| [transfer.left, transfer.arrived])
            .collect();
        let waiting: Vec<_> = only
            .into_iter()
            .filter(|leg| !settled.contains(&leg.sequence))
            .collect();
        ask.extend(doubtful_transfers(
            &pairs(&recorded),
            &waiting,
            &rates,
            &rejected,
        ));
        Ok(ask)
    }

    /// Records as a transfer the two transactions, in any order, that the
    /// person says are one. One recorded by a rule becomes theirs, and is not
    /// doubted again. Between currencies any amounts are taken: they know what
    /// they were charged.
    ///
    /// # Errors
    /// [`StoreError::NotATransfer`] when one of them is no longer
    /// unclassified or they do not match.
    pub async fn confirm_transfer(&mut self, one: i64, other: i64) -> Result<(), StoreError> {
        self.lock_ledger().await?;
        let already = query_scalar!(
            r#"SELECT EXISTS (SELECT FROM classification c
                              WHERE c.user_id = $1 AND c.about = $2 AND c.other_side = $3 AND c.decided_by = 'person'
                                AND NOT EXISTS (SELECT FROM ledger_transaction undo
                                                WHERE undo.user_id = c.user_id AND undo.reverses = c.sequence)) AS "already!""#,
            self.user.as_uuid(),
            one,
            other,
        )
        .fetch_one(&mut *self.tx)
        .await?;
        if already {
            return Ok(());
        }
        self.undo_transfer(one, Some(other)).await?;
        let legs = self.unclassified_legs().await?;
        self.classify_transfer(&legs, one, other, DecidedBy::Person)
            .await
    }

    /// Remembers that the two, in any order, are not a transfer, and undoes
    /// it if it was recorded as one.
    ///
    /// # Errors
    /// [`StoreError::NotATransfer`] when they could not be one anyway.
    pub async fn reject_transfer(&mut self, one: i64, other: i64) -> Result<(), StoreError> {
        self.lock_ledger().await?;
        self.undo_transfer(one, Some(other)).await?;
        let legs = self.unclassified_legs().await?;
        let (left, arrived) = opposites(&legs, one, other)?;
        query!(
            "INSERT INTO rejected_transfer (user_id, left_sequence, arrived_sequence) VALUES ($1, $2, $3) \
             ON CONFLICT DO NOTHING",
            self.user.as_uuid(),
            left.sequence,
            arrived.sequence,
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Undoes the transfer that `about` is half of, both halves, each on its
    /// own day. With `with`, only if that is its other half.
    pub(crate) async fn undo_transfer(
        &mut self,
        about: i64,
        with: Option<i64>,
    ) -> Result<(), StoreError> {
        let halves = query!(
            "SELECT t.sequence, t.value_date FROM classification c JOIN ledger_transaction t USING (user_id, sequence) \
             WHERE c.user_id = $1 AND (c.about = $2 AND c.other_side = coalesce($3, c.other_side) \
                                       OR c.other_side = $2 AND c.about = coalesce($3, c.about)) \
             AND NOT EXISTS (SELECT FROM ledger_transaction undo WHERE undo.user_id = t.user_id AND undo.reverses = t.sequence) \
             ORDER BY t.sequence",
            self.user.as_uuid(),
            about,
            with,
        )
        .fetch_all(&mut *self.tx)
        .await?;
        for half in halves {
            self.reverse_number(half.sequence, half.value_date).await?;
        }
        Ok(())
    }

    async fn classify_transfer(
        &mut self,
        legs: &[Candidate],
        one: i64,
        other: i64,
        decided_by: DecidedBy,
    ) -> Result<(), StoreError> {
        let (left, arrived) = opposites(legs, one, other)?;
        // Pesos are what is on its way, so that dollars move on their own day.
        let through = if left.amount.currency() == Currency::USD {
            arrived
        } else {
            left
        };
        let currency = through.amount.currency();
        let clearing = self
            .own_account(AccountSubtype::InternalTransferClearing, currency, left.day)
            .await?;
        for (leg, other) in [(left, arrived), (arrived, left)] {
            // Out of the very posting that was unclassified, so that nothing
            // of it is left.
            let original = self.transactions(leg.sequence - 1, 1).await?.pop();
            let original = original.ok_or(StoreError::NotATransfer)?.transaction;
            let amount = leg.amount.amount_minor();
            let mut postings: Vec<_> = original
                .postings()
                .iter()
                .filter(|posting| posting.account_id == leg.unclassified)
                .cloned()
                .collect();
            for posting in &mut postings {
                posting.amount_minor = amount;
            }
            let id = TransactionId::generate();
            let transaction = if leg.amount.currency() == currency {
                postings.push(Posting::new(&clearing, -amount));
                TransactionDraft {
                    id,
                    kind: TransactionKind::InternalTransfer,
                    value_date: leg.day,
                    sealed: None,
                    postings,
                }
            } else {
                self.exchange(id, leg, other, &clearing, postings).await?
            };
            let posted = self.post(transaction.balance()?).await?;
            query!(
                "INSERT INTO classification (user_id, sequence, about, other_side, decided_by) VALUES ($1, $2, $3, $4, $5)",
                self.user.as_uuid(),
                posted.sequence,
                leg.sequence,
                other.sequence,
                decided_by.as_str(),
            )
            .execute(&mut *self.tx)
            .await?;
        }
        Ok(())
    }

    /// The dollars of `leg`, taken out of `unclassified` by `postings`,
    /// exchanged for the pesos of `other` that `clearing` holds or awaits.
    async fn exchange(
        &mut self,
        id: TransactionId,
        leg: &Candidate,
        other: &Candidate,
        clearing: &Account,
        mut postings: Vec<Posting>,
    ) -> Result<TransactionDraft, StoreError> {
        for amount in [leg.amount, other.amount] {
            let trading = self
                .own_account(AccountSubtype::FxTrading, amount.currency(), leg.day)
                .await?;
            postings.push(Posting::new(&trading, -amount.amount_minor()));
        }
        postings.push(Posting::new(clearing, other.amount.amount_minor()));
        Ok(TransactionDraft {
            id,
            kind: TransactionKind::FxConversion,
            value_date: leg.day,
            sealed: None,
            postings,
        })
    }

    /// The person's account of a kind that they do not open themselves, opened
    /// the first time it is needed.
    async fn own_account(
        &mut self,
        subtype: AccountSubtype,
        currency: Currency,
        day: Date,
    ) -> Result<Account, StoreError> {
        let found = self
            .accounts()
            .await?
            .into_iter()
            .find(|account| account.subtype == subtype && account.currency == currency);
        if let Some(account) = found {
            return Ok(account);
        }
        self.open_account(NewAccount {
            subtype,
            currency,
            business_id: None,
            institution: None,
            opened_on: day,
        })
        .await
    }

    /// The official rates of the days `legs` moved, when some are in dollars.
    async fn rates_for(
        &mut self,
        legs: impl Iterator<Item = &Candidate> + Clone,
    ) -> Result<BTreeMap<Date, Rate>, StoreError> {
        let (base, quote) = (Currency::USD, Currency::COP);
        if !legs.clone().any(|leg| leg.amount.currency() == base) {
            return Ok(BTreeMap::new());
        }
        let days: BTreeSet<_> = legs.map(|leg| leg.day).collect();
        query!(
            "SELECT day, value_e8 FROM exchange_rate WHERE base = $1 AND quote = $2 AND day = ANY($3)",
            base.to_string(),
            quote.to_string(),
            &Vec::from_iter(days),
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(|row| {
            let value = RateValue::from_e8(row.value_e8).map_err(decode)?;
            let day = row.day;
            Ok((day, Rate { base, quote, day, value }))
        })
        .collect()
    }

    /// The pairs the person rejected, as they were even if corrected since.
    async fn rejected(&mut self) -> Result<Vec<Rejected>, StoreError> {
        let legs: BTreeMap<i64, Leg> = query!(
            r#"SELECT u.sequence, u.value_date, u.currency, -u.amount_minor AS "amount!", p.account_id
               FROM posting u
               JOIN account ua ON ua.user_id = u.user_id AND ua.id = u.account_id AND ua.subtype = 'unclassified'
               JOIN posting p ON p.user_id = u.user_id AND p.sequence = u.sequence AND p.currency = u.currency
               JOIN account a ON a.user_id = p.user_id AND a.id = p.account_id AND a.subtype = ANY($2)
               WHERE u.user_id = $1 AND u.sequence IN (
                 SELECT unnest(ARRAY[left_sequence, arrived_sequence]) FROM rejected_transfer WHERE user_id = $1)"#,
            self.user.as_uuid(),
            &own_subtypes(),
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(|row| {
            let leg = Leg {
                sequence: row.sequence,
                account: AccountId::from_uuid(row.account_id),
                day: row.value_date,
                amount: Money::new(row.amount, row.currency.parse().map_err(decode)?),
                other_side: OtherSide::Unknown,
            };
            Ok((row.sequence, leg))
        })
        .collect::<Result<_, StoreError>>()?;
        let pairs = query!(
            "SELECT left_sequence, arrived_sequence FROM rejected_transfer WHERE user_id = $1",
            self.user.as_uuid(),
        )
        .fetch_all(&mut *self.tx)
        .await?;
        let leg = |sequence| legs.get(&sequence).cloned();
        Ok(pairs
            .into_iter()
            .filter_map(|pair| {
                Some(Rejected {
                    left: leg(pair.left_sequence)?,
                    arrived: leg(pair.arrived_sequence)?,
                })
            })
            .collect())
    }

    /// What the person can still be asked about: not theirs yet, and in no
    /// transfer.
    async fn unclassified_legs(&mut self) -> Result<Vec<Candidate>, StoreError> {
        let mut legs = self.legs().await?;
        legs.retain(|leg| leg.recorded_with.is_none());
        Ok(legs)
    }

    /// What moved in one of the person's accounts and they have not classified.
    /// Leaves out what was only told in parts: which one moved is not known.
    async fn legs(&mut self) -> Result<Vec<Candidate>, StoreError> {
        query!(
            r#"SELECT t.sequence, t.value_date, u.account_id AS unclassified, u.currency, -u.amount_minor AS "amount!",
                      (array_agg(p.account_id))[1] AS "account!", u.counterparty_hmac IS NOT NULL AS "named!",
                      ARRAY(SELECT i.account_id FROM account_identifier i
                            WHERE i.user_id = u.user_id AND i.identifier_hmac = u.counterparty_hmac
                              AND i.removed_at IS NULL) AS "named_own!",
                      c.other_side AS "recorded_with?"
               FROM posting u
               JOIN account ua ON ua.user_id = u.user_id AND ua.id = u.account_id AND ua.subtype = 'unclassified'
               JOIN ledger_transaction t ON t.user_id = u.user_id AND t.sequence = u.sequence AND t.kind = 'standard'
               JOIN posting p ON p.user_id = u.user_id AND p.sequence = u.sequence AND p.currency = u.currency
               JOIN account a ON a.user_id = p.user_id AND a.id = p.account_id AND a.subtype = ANY($2)
               LEFT JOIN (SELECT * FROM classification standing
                          WHERE NOT EXISTS (SELECT FROM ledger_transaction undo
                                            WHERE undo.user_id = standing.user_id AND undo.reverses = standing.sequence)) c
                 ON c.user_id = u.user_id AND c.about = u.sequence
               WHERE u.user_id = $1
                 AND NOT EXISTS (SELECT FROM ledger_transaction undo WHERE undo.user_id = t.user_id AND undo.reverses = t.sequence)
                 AND c.decided_by IS DISTINCT FROM 'person'
                 AND NOT EXISTS (SELECT FROM posting v JOIN account va ON va.user_id = v.user_id AND va.id = v.account_id
                                 WHERE v.user_id = u.user_id AND v.sequence = u.sequence AND v.position <> u.position
                                   AND va.subtype = 'unclassified')
               GROUP BY u.user_id, t.sequence, t.value_date, u.account_id, u.currency, u.amount_minor, u.counterparty_hmac,
                        c.other_side
               HAVING count(*) = 1
               ORDER BY t.sequence"#,
            self.user.as_uuid(),
            &own_subtypes(),
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(|row| {
            let account = AccountId::from_uuid(row.account);
            let currency: Currency = row.currency.parse().map_err(decode)?;
            let own: Vec<_> = row.named_own.into_iter().map(AccountId::from_uuid).collect();
            let other_side = match (row.named, own.is_empty()) {
                (false, _) => OtherSide::Unknown,
                (true, true) => OtherSide::Other,
                // Some sources name the account they are about.
                (true, false) if own.contains(&account) => OtherSide::Unknown,
                (true, false) => OtherSide::Own(own),
            };
            Ok(Candidate {
                leg: Leg {
                    sequence: row.sequence,
                    account,
                    day: row.value_date,
                    amount: Money::new(row.amount, currency),
                    other_side,
                },
                unclassified: AccountId::from_uuid(row.unclassified),
                recorded_with: row.recorded_with,
            })
        })
        .collect()
    }
}

/// The two halves of each recorded transfer, what left first.
fn pairs(recorded: &[Candidate]) -> Vec<(Leg, Leg)> {
    let by_sequence: BTreeMap<_, _> = recorded.iter().map(|leg| (leg.sequence, leg)).collect();
    recorded
        .iter()
        .filter(|leg| leg.amount.amount_minor() < 0)
        .filter_map(|left| {
            let arrived = by_sequence.get(&left.recorded_with?)?;
            Some((left.leg.clone(), arrived.leg.clone()))
        })
        .collect()
}

/// What left and what arrived, if the two can be a transfer.
fn opposites(
    legs: &[Candidate],
    one: i64,
    other: i64,
) -> Result<(&Candidate, &Candidate), StoreError> {
    let leg = |sequence| legs.iter().find(|leg| leg.sequence == sequence);
    let (Some(one), Some(other)) = (leg(one), leg(other)) else {
        return Err(StoreError::NotATransfer);
    };
    let same_currency = one.amount.currency() == other.amount.currency();
    let opposite = one.amount.amount_minor().signum() == -other.amount.amount_minor().signum();
    if one.account == other.account
        || !opposite
        || same_currency && one.amount.checked_neg()? != other.amount
    {
        return Err(StoreError::NotATransfer);
    }
    Ok(if one.amount.amount_minor() < 0 {
        (one, other)
    } else {
        (other, one)
    })
}

fn own_subtypes() -> [String; 4] {
    AccountSubtype::OWN.map(|subtype| subtype.as_str().to_owned())
}
