//! The ledger's domain: what a person's businesses, accounts and contracts
//! are. No I/O; `store` persists it.

#![deny(clippy::float_arithmetic)]

mod account;
mod business;
mod contract;
mod date_range;
mod id;
mod text_enum;

pub use account::{Account, AccountKind, AccountSubtype};
pub use business::{Business, BusinessKind};
pub use contract::{ArlRiskClass, Contract, ContractStatus, ContractTerm, WithholdingProfile};
pub use date_range::{DateRange, EmptyRange};
pub use id::{AccountId, BusinessId, ContractId};
pub use text_enum::UnknownValue;
