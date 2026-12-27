//! The ledger's domain: a person's businesses, accounts and contracts, and
//! the double-entry transactions between those accounts. No I/O; `store` persists it.

#![deny(clippy::float_arithmetic)]

mod account;
mod business;
mod contract;
mod id;
mod rate;
mod text_enum;
mod transaction;

pub use account::{Account, AccountKind, AccountSubtype};
pub use business::{Business, BusinessKind};
pub use contract::{ArlRiskClass, Contract, ContractStatus, ContractTerm, WithholdingProfile};
pub use id::{AccountId, BusinessId, ContractId, PurposeId, TransactionId};
pub use rate::{InvalidRate, Rate, RateSource, RateValue};
pub use text_enum::UnknownValue;
pub use transaction::{
    BalancedTransaction, LedgerError, PostedTransaction, Posting, TransactionDraft, TransactionKind,
};
