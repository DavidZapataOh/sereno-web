//! Encrypts what a person's rows say about them under a key of their own, so
//! that destroying the key leaves every copy unreadable, backups included.
//!
//! Built on the hierarchical keyring of the AWS Encryption SDK:
//! <https://docs.aws.amazon.com/encryption-sdk/latest/developer-guide/use-hierarchical-keyring.html>.

mod document;
mod files;
mod keys;
mod receipts;
mod sealing;

pub use document::{DocumentKey, DocumentKind};
pub use files::{Files, MAX_FILE_BYTES};
pub use keys::{KeyAdmin, KeyStoreConfig, Vault};
pub use receipts::ReceiptSigner;
pub use sealing::{Entity, Place};

/// An error of the library or of AWS, as it came.
pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    /// There is no key: it was never created, or it was destroyed.
    #[error("there is no such key")]
    NoKey,
    /// Their key was destroyed, and they never get another.
    #[error("the person's key was destroyed")]
    Destroyed,
    /// Altered, sealed for another place, or under a key destroyed since.
    #[error("the sealed value does not belong here or was altered")]
    Rejected,
    /// AWS did not answer, or not as it should. Trying again may work.
    #[error("AWS cannot be reached")]
    Unavailable(#[source] BoxError),
    #[error("there is no such file")]
    Missing,
    #[error("the file is larger than what is taken")]
    TooLarge,
    #[error("the value cannot be encoded")]
    Encode,
    /// It opened, but it does not hold what was expected.
    #[error("the opened value has another shape")]
    Decode,
}

impl VaultError {
    pub(crate) fn unavailable(error: impl Into<BoxError>) -> Self {
        Self::Unavailable(error.into())
    }
}
