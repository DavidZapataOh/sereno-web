use common::{Currency, UserId};
use sha2::{Digest as _, Sha256};
use time::{Date, OffsetDateTime};

use crate::{
    Account, AccountId, AccountKind, BusinessId, ContractId, PurposeId, TransactionId,
    text_enum::text_enum,
};

text_enum! {
    TransactionKind {
        Standard = "standard",
        /// What an account held when the person added it.
        OpeningBalance = "opening_balance",
        /// Money set aside, between memo accounts.
        Allocation = "allocation",
        InternalTransfer = "internal_transfer",
        FxConversion = "fx_conversion",
        Reversal = "reversal",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LedgerError {
    #[error("a transaction needs postings")]
    Empty,
    #[error("posting {index} has an amount that cannot be posted")]
    InvalidAmount { index: usize },
    /// `memo` tells money set aside from real money: each balances on its own.
    #[error("{currency} postings do not sum zero (memo: {memo})")]
    Unbalanced { currency: Currency, memo: bool },
    #[error("only `BalancedTransaction::reversal` makes a reversal")]
    ReversalDraft,
    #[error("a reversal cannot be reversed; post the transaction again")]
    ReversalOfReversal,
}

/// One leg: what a transaction adds to an account (debit, positive) or takes
/// from it (credit, negative).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Posting {
    pub account_id: AccountId,
    pub currency: Currency,
    pub amount_minor: i64,
    pub business_id: Option<BusinessId>,
    pub category: Option<String>,
    pub purpose_id: Option<PurposeId>,
    pub contract_id: Option<ContractId>,
    pub counterparty_hmac: Option<[u8; 32]>,
    pub memo: bool,
}

impl Posting {
    #[must_use]
    pub fn new(account: &Account, amount_minor: i64) -> Self {
        Self {
            account_id: account.id,
            currency: account.currency,
            amount_minor,
            business_id: None,
            category: None,
            purpose_id: None,
            contract_id: None,
            counterparty_hmac: None,
            memo: matches!(account.subtype.kind(), AccountKind::Memo),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionDraft {
    /// Chosen before posting, so that `sealed` can be encrypted for it.
    pub id: TransactionId,
    pub kind: TransactionKind,
    /// The day it happened, in the person's calendar.
    pub value_date: Date,
    /// Its description, already encrypted with the person's key.
    pub sealed: Option<Vec<u8>>,
    pub postings: Vec<Posting>,
}

impl TransactionDraft {
    /// # Errors
    /// Returns why it cannot be posted.
    pub fn balance(self) -> Result<BalancedTransaction, LedgerError> {
        if self.kind == TransactionKind::Reversal {
            return Err(LedgerError::ReversalDraft);
        }
        if self.postings.is_empty() {
            return Err(LedgerError::Empty);
        }
        // i64::MIN has no opposite, so it could never be reversed.
        if let Some(index) = self
            .postings
            .iter()
            .position(|posting| matches!(posting.amount_minor, 0 | i64::MIN))
        {
            return Err(LedgerError::InvalidAmount { index });
        }
        for Posting { currency, memo, .. } in &self.postings {
            let sum: i128 = self
                .postings
                .iter()
                .filter(|other| other.currency == *currency && other.memo == *memo)
                .map(|posting| i128::from(posting.amount_minor))
                .sum();
            if sum != 0 {
                return Err(LedgerError::Unbalanced {
                    currency: *currency,
                    memo: *memo,
                });
            }
        }
        Ok(BalancedTransaction {
            id: self.id,
            kind: self.kind,
            value_date: self.value_date,
            reverses: None,
            sealed: self.sealed,
            postings: self.postings,
        })
    }
}

/// A transaction that sums zero in each currency, ready to post.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalancedTransaction {
    id: TransactionId,
    kind: TransactionKind,
    value_date: Date,
    reverses: Option<i64>,
    sealed: Option<Vec<u8>>,
    postings: Vec<Posting>,
}

impl BalancedTransaction {
    /// Undoes `original` as of `value_date`. The original stays.
    ///
    /// # Errors
    /// Returns [`LedgerError::ReversalOfReversal`] when `original` is one.
    pub fn reversal(original: PostedTransaction, value_date: Date) -> Result<Self, LedgerError> {
        if original.transaction.kind == TransactionKind::Reversal {
            return Err(LedgerError::ReversalOfReversal);
        }
        let mut postings = original.transaction.postings;
        for posting in &mut postings {
            posting.amount_minor = -posting.amount_minor;
        }
        Ok(Self {
            id: TransactionId::generate(),
            kind: TransactionKind::Reversal,
            value_date,
            reverses: Some(original.sequence),
            sealed: None,
            postings,
        })
    }

    /// A transaction as it was stored.
    #[must_use]
    pub const fn from_stored(
        id: TransactionId,
        kind: TransactionKind,
        value_date: Date,
        reverses: Option<i64>,
        sealed: Option<Vec<u8>>,
        postings: Vec<Posting>,
    ) -> Self {
        Self {
            id,
            kind,
            value_date,
            reverses,
            sealed,
            postings,
        }
    }

    #[must_use]
    pub const fn id(&self) -> TransactionId {
        self.id
    }

    #[must_use]
    pub const fn kind(&self) -> TransactionKind {
        self.kind
    }

    #[must_use]
    pub const fn value_date(&self) -> Date {
        self.value_date
    }

    /// Sequence number of the transaction this one undoes.
    #[must_use]
    pub const fn reverses(&self) -> Option<i64> {
        self.reverses
    }

    #[must_use]
    pub fn sealed(&self) -> Option<&[u8]> {
        self.sealed.as_deref()
    }

    #[must_use]
    pub fn postings(&self) -> &[Posting] {
        &self.postings
    }

    /// The transaction's link in the person's chain: SHA-256 of the previous
    /// link and of everything this one says, so that nothing in it can change
    /// without breaking it. The first link follows 32 zero bytes.
    ///
    /// The encoding is fixed: the links already stored depend on it. Integers
    /// are big-endian, variable-length values carry their length, and optional
    /// ones a presence byte. Encrypted text goes in as stored, so a chain
    /// verifies without the person's key.
    #[must_use]
    pub fn link(
        &self,
        user: UserId,
        sequence: i64,
        recorded_at: OffsetDateTime,
        previous: &[u8; 32],
    ) -> [u8; 32] {
        let mut encoding = Encoding(Sha256::new());
        encoding.0.update(previous);
        encoding.0.update([1]); // Encoding version.
        encoding.0.update(user.as_uuid());
        encoding.0.update(self.id.as_uuid());
        encoding.0.update(sequence.to_be_bytes());
        encoding
            .0
            .update((recorded_at.unix_timestamp_nanos() / 1_000).to_be_bytes());
        encoding.bytes(self.kind.as_str().as_bytes());
        encoding
            .0
            .update(self.value_date.to_julian_day().to_be_bytes());
        encoding.optional(self.reverses.map(i64::to_be_bytes));
        encoding.optional(self.sealed.as_deref());
        encoding.length(self.postings.len());
        for posting in &self.postings {
            encoding.0.update(posting.account_id.as_uuid());
            encoding.bytes(posting.currency.to_string().as_bytes());
            encoding.0.update(posting.amount_minor.to_be_bytes());
            encoding.optional(posting.business_id.as_ref().map(BusinessId::as_uuid));
            encoding.optional(posting.category.as_deref());
            encoding.optional(posting.purpose_id.as_ref().map(PurposeId::as_uuid));
            encoding.optional(posting.contract_id.as_ref().map(ContractId::as_uuid));
            encoding.optional(posting.counterparty_hmac);
        }
        encoding.0.finalize().into()
    }
}

struct Encoding(Sha256);

impl Encoding {
    fn length(&mut self, length: usize) {
        self.0.update((length as u64).to_be_bytes());
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.length(bytes.len());
        self.0.update(bytes);
    }

    fn optional(&mut self, value: Option<impl AsRef<[u8]>>) {
        self.0.update([u8::from(value.is_some())]);
        if let Some(value) = value {
            self.bytes(value.as_ref());
        }
    }
}

/// A transaction and its place in the person's ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostedTransaction {
    /// Its number in the person's ledger, from 1, without gaps. What Sereno
    /// knew at a moment is everything up to a number.
    pub sequence: i64,
    pub recorded_at: OffsetDateTime,
    pub hash: [u8; 32],
    pub transaction: BalancedTransaction,
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use time::macros::{date, datetime};
    use uuid::Uuid;

    use super::*;
    use crate::AccountSubtype;

    fn account(subtype: AccountSubtype, currency: Currency) -> Account {
        Account {
            id: AccountId::generate(),
            subtype,
            currency,
            business_id: None,
            institution: None,
            opened_on: date!(2026 - 01 - 01),
            closed_on: None,
        }
    }

    fn draft(postings: Vec<Posting>) -> TransactionDraft {
        TransactionDraft {
            id: TransactionId::generate(),
            kind: TransactionKind::Standard,
            value_date: date!(2026 - 03 - 15),
            sealed: None,
            postings,
        }
    }

    #[test]
    fn each_currency_and_the_money_set_aside_balance_on_their_own() {
        let bank = account(AccountSubtype::BankDeposit, Currency::COP);
        let wallet = account(AccountSubtype::UsdWallet, Currency::USD);
        let envelope = account(AccountSubtype::PurposeEnvelope, Currency::COP);
        let unbalanced = |currency, memo| Err(LedgerError::Unbalanced { currency, memo });
        for (legs, expected) in [
            (vec![], Err(LedgerError::Empty)),
            (vec![(&bank, 1)], unbalanced(Currency::COP, false)),
            (
                vec![(&bank, 1), (&wallet, -1)],
                unbalanced(Currency::COP, false),
            ),
            (
                vec![(&envelope, 1), (&bank, -1)],
                unbalanced(Currency::COP, true),
            ),
            (
                vec![(&bank, 1), (&bank, -1), (&bank, 0)],
                Err(LedgerError::InvalidAmount { index: 2 }),
            ),
            (
                vec![(&bank, i64::MIN), (&bank, i64::MAX), (&bank, 1)],
                Err(LedgerError::InvalidAmount { index: 0 }),
            ),
            (
                vec![(&bank, i64::MAX), (&bank, i64::MAX), (&bank, 2)],
                unbalanced(Currency::COP, false),
            ),
            (
                vec![(&bank, 5), (&bank, -5), (&wallet, 7), (&wallet, -7)],
                Ok(()),
            ),
        ] {
            let postings = legs
                .into_iter()
                .map(|(account, amount)| Posting::new(account, amount))
                .collect();
            assert_eq!(draft(postings).balance().map(|_| ()), expected);
        }
        assert_eq!(
            TransactionDraft {
                kind: TransactionKind::Reversal,
                ..draft(vec![Posting::new(&bank, 1), Posting::new(&bank, -1)])
            }
            .balance(),
            Err(LedgerError::ReversalDraft)
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 40 * ProptestConfig::default().cases, failure_persistence: None, ..ProptestConfig::default() })]

        #[test]
        fn a_draft_balances_exactly_when_it_sums_zero(
            amounts in prop::collection::vec((1..=i64::MAX).prop_flat_map(|n| prop_oneof![Just(n), Just(-n)]), 1..6),
            close in any::<bool>(),
        ) {
            let bank = account(AccountSubtype::BankDeposit, Currency::COP);
            let mut amounts = amounts;
            if close && let Ok(rest) = i64::try_from(-amounts.iter().copied().map(i128::from).sum::<i128>())
                && rest != 0 && rest != i64::MIN
            {
                amounts.push(rest);
            }
            let zero = amounts.iter().copied().map(i128::from).sum::<i128>() == 0;
            let postings = amounts.iter().map(|amount| Posting::new(&bank, *amount)).collect();
            prop_assert_eq!(draft(postings).balance().is_ok(), zero);
        }
    }

    /// Links already stored depend on this value: a change here breaks every
    /// person's chain.
    #[test]
    fn the_encoding_never_changes() {
        let id = |n: u8| Uuid::from_bytes([n; 16]);
        let leg = |n, amount_minor| Posting {
            account_id: AccountId::from_uuid(id(n)),
            currency: Currency::COP,
            amount_minor,
            business_id: Some(BusinessId::from_uuid(id(4))),
            category: Some("transport".into()),
            purpose_id: None,
            contract_id: Some(ContractId::from_uuid(id(5))),
            counterparty_hmac: Some([6; 32]),
            memo: false,
        };
        let transaction = BalancedTransaction::from_stored(
            TransactionId::from_uuid(id(1)),
            TransactionKind::Standard,
            date!(2026 - 03 - 15),
            None,
            Some(vec![9; 3]),
            vec![leg(2, 100), leg(3, -100)],
        );
        let link = transaction.link(
            UserId::new(id(7)),
            42,
            datetime!(2026-03-16 01:02:03.000004 UTC),
            &[8; 32],
        );
        let hex = link.map(|byte| format!("{byte:02x}")).concat();
        assert_eq!(
            hex,
            "310cc5d81835d4634b53b9364bc9c7b2e45a2f2ebd91c0720f5ade0ffaec4a45"
        );
    }
}
