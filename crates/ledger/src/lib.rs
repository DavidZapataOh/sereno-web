//! The ledger's domain: a person's businesses, accounts and contracts, and
//! the double-entry transactions between those accounts. No I/O; `store` persists it.

#![deny(clippy::float_arithmetic)]

mod account;
mod business;
mod contract;
mod conversion;
mod debt;
mod holding;
mod id;
mod origin;
mod rate;
mod report;
mod text_enum;
mod transaction;
mod transfer;

pub use account::{Account, AccountKind, AccountSubtype};
pub use business::{Business, BusinessKind};
pub use contract::{ArlRiskClass, Contract, ContractStatus, ContractTerm, WithholdingProfile};
pub use conversion::{Conversion, ConversionSide};
pub use debt::{CostUnknown, DebtCost, Standing, effective_annual_cost};
pub use holding::{Disposal, Holding, Lot, LotMethod, Movement};
pub use id::{AccountId, BusinessId, ContractId, DocumentId, PurposeId, TransactionId};
pub use origin::{
    Changes, Extractor, ExtractorKind, Fact, KnownFact, Origin, Place, Reading, Source, SourceKey,
    SourceKind, compare,
};
pub use rate::{InvalidRate, Rate, RateSource, RateValue};
pub use report::{
    Crossing, DepositSource, LineKind, Part, Position, Reported, ResultLine, Results, Share,
    share_out,
};
pub use text_enum::UnknownValue;
pub use transaction::{
    BalancedTransaction, LedgerError, PostedTransaction, Posting, TransactionDraft, TransactionKind,
};
pub use transfer::{Leg, OtherSide, Rejected, Transfer, doubtful_transfers, find_transfers};
