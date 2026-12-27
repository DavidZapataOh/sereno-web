//! Posts to a person's ledger and reads it as it was known at any moment.

use common::{Currency, Money};
use ledger::{
    AccountId, BalancedTransaction, BusinessId, ContractId, PostedTransaction, Posting, PurposeId,
    TransactionId,
};
use sqlx::{query, query_scalar, types::Uuid};
use time::{Date, OffsetDateTime};

use crate::repository::{StoreError, UnitOfWork, decode};

/// Transactions held in memory at a time while a chain is verified.
const PAGE: i64 = 1_000;

/// Where a transaction ended up in the person's ledger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Posted {
    pub id: TransactionId,
    pub sequence: i64,
    pub recorded_at: OffsetDateTime,
}

pub(crate) fn hash(bytes: Vec<u8>) -> Result<[u8; 32], StoreError> {
    bytes
        .try_into()
        .map_err(|_| decode(ledger::UnknownValue("hash")))
}

#[allow(clippy::missing_errors_doc)] // The same for all: see `UnitOfWork`.
impl UnitOfWork {
    /// Adds `transaction` to the end of the person's ledger. Until this unit
    /// of work ends, no other can post for the same person.
    pub async fn post(&mut self, transaction: BalancedTransaction) -> Result<Posted, StoreError> {
        self.lock_ledger().await?;
        // A new statement, so it sees what the previous holder of the lock
        // committed. The clock may be set back; the ledger never goes back.
        let last = query!(
            r#"SELECT coalesce(last.sequence, 0) AS "sequence!",
                      coalesce(last.hash, '\x0000000000000000000000000000000000000000000000000000000000000000') AS "hash!",
                      greatest(clock_timestamp(), last.recorded_at) AS "now!"
               FROM (SELECT) AS always
               LEFT JOIN (SELECT sequence, hash, recorded_at FROM ledger_transaction
                          WHERE user_id = $1 ORDER BY sequence DESC LIMIT 1) AS last ON true"#,
            self.user.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let posted = Posted {
            id: transaction.id(),
            sequence: last.sequence + 1,
            recorded_at: last.now,
        };
        let link = transaction.link(
            self.user,
            posted.sequence,
            posted.recorded_at,
            &hash(last.hash)?,
        );
        query!(
            "INSERT INTO ledger_transaction (user_id, sequence, id, recorded_at, value_date, kind, reverses, sealed, hash) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
            self.user.as_uuid(),
            posted.sequence,
            posted.id.as_uuid(),
            posted.recorded_at,
            transaction.value_date(),
            transaction.kind().as_str(),
            transaction.reverses(),
            transaction.sealed(),
            &link[..],
        )
        .execute(&mut *self.tx)
        .await?;

        let postings = transaction.postings();
        let accounts: Vec<Uuid> = postings
            .iter()
            .map(|leg| *leg.account_id.as_uuid())
            .collect();
        let currencies: Vec<String> = postings
            .iter()
            .map(|leg| leg.currency.to_string())
            .collect();
        let amounts: Vec<i64> = postings.iter().map(|leg| leg.amount_minor).collect();
        let businesses: Vec<Option<Uuid>> = postings
            .iter()
            .map(|leg| leg.business_id.map(|id| *id.as_uuid()))
            .collect();
        let categories: Vec<Option<&str>> =
            postings.iter().map(|leg| leg.category.as_deref()).collect();
        let purposes: Vec<Option<Uuid>> = postings
            .iter()
            .map(|leg| leg.purpose_id.map(|id| *id.as_uuid()))
            .collect();
        let contracts: Vec<Option<Uuid>> = postings
            .iter()
            .map(|leg| leg.contract_id.map(|id| *id.as_uuid()))
            .collect();
        let counterparties: Vec<Option<&[u8]>> = postings
            .iter()
            .map(|leg| leg.counterparty_hmac.as_ref().map(<[u8; 32]>::as_slice))
            .collect();
        query!(
            "INSERT INTO posting (user_id, sequence, position, value_date, account_id, currency, amount_minor, \
             business_id, category, purpose_id, contract_id, counterparty_hmac) \
             SELECT $1, $2, position, $3, account_id, currency, amount_minor, \
             business_id, category, purpose_id, contract_id, counterparty_hmac \
             FROM unnest($4::uuid[], $5::text[], $6::bigint[], $7::uuid[], $8::text[], $9::uuid[], $10::uuid[], $11::bytea[]) \
             WITH ORDINALITY AS leg (account_id, currency, amount_minor, business_id, category, purpose_id, contract_id, counterparty_hmac, position)",
            self.user.as_uuid(),
            posted.sequence,
            transaction.value_date(),
            &accounts,
            &currencies,
            &amounts,
            &businesses as _,
            &categories as _,
            &purposes as _,
            &contracts as _,
            &counterparties as _,
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(posted)
    }

    /// Keeps others from posting for the person until this unit ends.
    pub(crate) async fn lock_ledger(&mut self) -> Result<(), StoreError> {
        query!(
            "SELECT user_id FROM person WHERE user_id = $1 FOR NO KEY UPDATE",
            self.user.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Undoes a posted transaction as of `value_date` with its opposite, and
    /// before it the transfer it was half of, if any. A second reversal of the
    /// same transaction is rejected.
    ///
    /// # Errors
    /// [`StoreError::HalfATransfer`] for a transaction that classifies
    /// another: [`UnitOfWork::reject_transfer`] undoes both halves.
    pub async fn reverse(
        &mut self,
        id: TransactionId,
        value_date: Date,
    ) -> Result<Posted, StoreError> {
        self.lock_ledger().await?;
        let sequence = query_scalar!(
            "SELECT sequence FROM ledger_transaction WHERE user_id = $1 AND id = $2",
            self.user.as_uuid(),
            id.as_uuid(),
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let is_half = query_scalar!(
            r#"SELECT EXISTS (SELECT FROM classification WHERE user_id = $1 AND sequence = $2) AS "is_half!""#,
            self.user.as_uuid(),
            sequence,
        )
        .fetch_one(&mut *self.tx)
        .await?;
        if is_half {
            return Err(StoreError::HalfATransfer);
        }
        self.undo_transfer(sequence, None).await?;
        self.reverse_number(sequence, value_date).await
    }

    pub(crate) async fn reverse_number(
        &mut self,
        sequence: i64,
        value_date: Date,
    ) -> Result<Posted, StoreError> {
        let original = self
            .transactions(sequence - 1, 1)
            .await?
            .pop()
            .ok_or(sqlx::Error::RowNotFound)?;
        self.post(BalancedTransaction::reversal(original, value_date)?)
            .await
    }

    /// The number of the person's last transaction, 0 if none. A figure read
    /// up to it can be read again at any time.
    pub async fn last_sequence(&mut self) -> Result<i64, StoreError> {
        Ok(query_scalar!(
            r#"SELECT coalesce(max(sequence), 0) AS "sequence!" FROM ledger_transaction WHERE user_id = $1"#,
            self.user.as_uuid(),
        )
        .fetch_one(&mut *self.tx)
        .await?)
    }

    /// The number of the last transaction recorded by `instant`, 0 if none.
    /// Close to the present the answer can still grow: a transaction is seen
    /// once its unit of work commits, some time after it was recorded.
    pub async fn sequence_at(&mut self, instant: OffsetDateTime) -> Result<i64, StoreError> {
        Ok(query_scalar!(
            r#"SELECT coalesce((SELECT sequence FROM ledger_transaction
                                WHERE user_id = $1 AND recorded_at <= $2
                                ORDER BY sequence DESC LIMIT 1), 0) AS "sequence!""#,
            self.user.as_uuid(),
            instant,
        )
        .fetch_one(&mut *self.tx)
        .await?)
    }

    /// What each account held at the end of `value_date`, counting only
    /// transactions numbered up to `known`. Accounts without movements by
    /// then are left out.
    pub async fn balances(
        &mut self,
        value_date: Date,
        known: i64,
    ) -> Result<Vec<(AccountId, Money)>, StoreError> {
        query!(
            r#"SELECT account_id, currency, sum(amount_minor)::bigint AS "balance!" FROM posting
               WHERE user_id = $1 AND value_date <= $2 AND sequence <= $3
               GROUP BY account_id, currency ORDER BY account_id"#,
            self.user.as_uuid(),
            value_date,
            known,
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(|row| {
            let currency: Currency = row.currency.parse().map_err(decode)?;
            Ok((
                AccountId::from_uuid(row.account_id),
                Money::new(row.balance, currency),
            ))
        })
        .collect()
    }

    /// Up to `limit` transactions numbered after `after`, in order.
    pub async fn transactions(
        &mut self,
        after: i64,
        limit: i64,
    ) -> Result<Vec<PostedTransaction>, StoreError> {
        let rows = query!(
            "SELECT sequence, id, recorded_at, value_date, kind, reverses, sealed, hash \
             FROM ledger_transaction WHERE user_id = $1 AND sequence > $2 ORDER BY sequence LIMIT $3",
            self.user.as_uuid(),
            after,
            limit,
        )
        .fetch_all(&mut *self.tx)
        .await?;
        let Some(last) = rows.last().map(|row| row.sequence) else {
            return Ok(Vec::new());
        };
        let mut legs = query!(
            r#"SELECT p.sequence, p.account_id, p.currency, p.amount_minor, p.business_id, p.category,
                      p.purpose_id, p.contract_id, p.counterparty_hmac, a.kind = 'memo' AS "memo!"
               FROM posting p JOIN account a ON a.user_id = p.user_id AND a.id = p.account_id
               WHERE p.user_id = $1 AND p.sequence > $2 AND p.sequence <= $3
               ORDER BY p.sequence, p.position"#,
            self.user.as_uuid(),
            after,
            last,
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .peekable();

        rows.into_iter()
            .map(|row| {
                let mut postings = Vec::new();
                while let Some(leg) = legs.next_if(|leg| leg.sequence == row.sequence) {
                    postings.push(Posting {
                        account_id: AccountId::from_uuid(leg.account_id),
                        currency: leg.currency.parse().map_err(decode)?,
                        amount_minor: leg.amount_minor,
                        business_id: leg.business_id.map(BusinessId::from_uuid),
                        category: leg.category,
                        purpose_id: leg.purpose_id.map(PurposeId::from_uuid),
                        contract_id: leg.contract_id.map(ContractId::from_uuid),
                        counterparty_hmac: leg.counterparty_hmac.map(hash).transpose()?,
                        memo: leg.memo,
                    });
                }
                Ok(PostedTransaction {
                    sequence: row.sequence,
                    recorded_at: row.recorded_at,
                    hash: hash(row.hash)?,
                    transaction: BalancedTransaction::from_stored(
                        TransactionId::from_uuid(row.id),
                        row.kind.parse().map_err(decode)?,
                        row.value_date,
                        row.reverses,
                        row.sealed,
                        postings,
                    ),
                })
            })
            .collect()
    }

    /// The first number whose transaction is missing or is not what was
    /// posted, if any. Of a run rewritten with links of its own, the last.
    pub async fn broken_link(&mut self) -> Result<Option<i64>, StoreError> {
        // Read first: what is posted while the chain is read comes after it.
        let Some(end) = self.ledger_end().await? else {
            return Ok(None);
        };
        // Postings repeat the transaction's day, which the link covers once.
        let misdated = query_scalar!(
            "SELECT min(p.sequence) FROM posting p JOIN ledger_transaction t USING (user_id, sequence) \
             WHERE p.user_id = $1 AND p.value_date <> t.value_date",
            self.user.as_uuid(),
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let unlinked = self.first_unlinked(end).await?;
        // A person erased meanwhile has no ledger left to be broken.
        if self.ledger_end().await?.is_none() {
            return Ok(None);
        }
        Ok(misdated.into_iter().chain(unlinked).min())
    }

    /// The number and hash of the person's last transaction, as recorded when
    /// it was posted. `None` when there is no such person.
    async fn ledger_end(&mut self) -> Result<Option<(i64, [u8; 32])>, StoreError> {
        query!(
            "SELECT ledger_sequence, ledger_hash FROM person WHERE user_id = $1",
            self.user.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .map(|end| {
            let last = end.ledger_hash.map(hash).transpose()?;
            Ok((end.ledger_sequence, last.unwrap_or_default()))
        })
        .transpose()
    }

    async fn first_unlinked(&mut self, end: (i64, [u8; 32])) -> Result<Option<i64>, StoreError> {
        let (mut sequence, mut previous) = (0, [0; 32]);
        loop {
            let page = self.transactions(sequence, PAGE).await?;
            if page.is_empty() {
                break;
            }
            for posted in page {
                sequence += 1;
                let link =
                    posted
                        .transaction
                        .link(self.user, sequence, posted.recorded_at, &previous);
                if posted.sequence != sequence
                    || posted.hash != link
                    || (sequence == end.0 && end.1 != link)
                {
                    return Ok(Some(sequence));
                }
                previous = link;
            }
        }
        if sequence < end.0 {
            return Ok(Some(sequence + 1));
        }
        // What came after the end must have moved it.
        let end = self.ledger_end().await?.map_or(sequence, |end| end.0);
        Ok((sequence > end).then_some(end + 1))
    }
}
