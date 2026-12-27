//! Encrypts what a person's rows say about them under a key of their own, so
//! that destroying the key leaves every copy unreadable, backups included.
//!
//! Built on the hierarchical keyring of the AWS Encryption SDK:
//! <https://docs.aws.amazon.com/encryption-sdk/latest/developer-guide/use-hierarchical-keyring.html>.

mod keys;
mod sealing;

pub use keys::{KeyAdmin, KeyStoreConfig, Vault};
pub use sealing::{Entity, Place};

/// An error of the library or of AWS, as it came.
pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    /// The person has no key: it was never created, or it was destroyed.
    #[error("the person has no key")]
    NoKey,
    /// Altered, sealed for another place, or under a key destroyed since.
    #[error("the sealed value does not belong here or was altered")]
    Rejected,
    /// The key store or KMS did not answer. Trying again may work.
    #[error("the keys cannot be reached")]
    Unavailable(#[source] BoxError),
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
