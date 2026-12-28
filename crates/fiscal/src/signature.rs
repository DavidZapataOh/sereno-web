use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, UtcOffset};

use crate::{Receipt, receipt::hexadecimal, sha256};

/// A receipt that Sereno gave, and when. It says nothing of whose it is:
/// whoever keeps it knows. Only checking the signature gives the receipt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedReceipt {
    receipt: Receipt,
    #[serde(with = "time::serde::rfc3339")]
    issued_at: OffsetDateTime,
    key: String,
    /// Ed25519 over the SHA-256 of the rest in canonical JSON, in hexadecimal. It
    /// is of what the text says, not of how: `4500` and `4500.0` are one number.
    signature: String,
}

/// What the signature is over, by its hash: KMS takes 4,096 bytes at most, and a
/// receipt may have more. The schema of the receipt sets it apart from
/// anything else signed with the same key.
#[derive(Serialize)]
struct Signed<'a> {
    receipt: &'a Receipt,
    #[serde(with = "time::serde::rfc3339")]
    issued_at: OffsetDateTime,
    key: &'a str,
}

/// A key that signs or signed receipts. It is no secret, and it has to be kept
/// for as long as they have to be checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicKey {
    pub id: String,
    pub bytes: [u8; 32],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SignatureError {
    #[error("no known key has the name in the receipt")]
    UnknownKey,
    #[error("the receipt was not signed with that key, or was changed since")]
    Invalid,
}

impl Receipt {
    /// `sign` makes the Ed25519 signature of what it is given with the secret of
    /// the key named `key`.
    ///
    /// # Panics
    ///
    /// Never for a date of this era: the text of a date takes a year up to 9999.
    #[must_use]
    pub fn sign(
        self,
        issued_at: OffsetDateTime,
        key: &str,
        sign: impl FnOnce(&[u8]) -> [u8; 64],
    ) -> SignedReceipt {
        let mut signed = SignedReceipt {
            receipt: self,
            issued_at: issued_at.to_offset(UtcOffset::UTC),
            key: key.to_owned(),
            signature: String::new(),
        };
        signed.signature = hexadecimal(sign(&signed.message()));
        signed
    }
}

impl SignedReceipt {
    /// The receipt and when it was given, once it is known that Sereno signed
    /// both. Whether its answer is right is for [`Receipt::replay`] to tell.
    ///
    /// # Errors
    ///
    /// Returns an error when none of `keys` has the name in the receipt, or the
    /// signature is not of that key and this receipt.
    pub fn verify(&self, keys: &[PublicKey]) -> Result<(&Receipt, OffsetDateTime), SignatureError> {
        let key = keys
            .iter()
            .find(|key| key.id == self.key)
            .ok_or(SignatureError::UnknownKey)?;
        let key = VerifyingKey::from_bytes(&key.bytes).map_err(|_| SignatureError::Invalid)?;
        let signature = bytes(&self.signature).ok_or(SignatureError::Invalid)?;
        key.verify_strict(&self.message(), &Signature::from_bytes(&signature))
            .map_err(|_| SignatureError::Invalid)?;
        Ok((&self.receipt, self.issued_at))
    }

    fn message(&self) -> [u8; 32] {
        sha256(&Signed {
            receipt: &self.receipt,
            issued_at: self.issued_at,
            key: &self.key,
        })
    }
}

/// Only as [`hexadecimal`] writes them: one signature has one text.
fn bytes(text: &str) -> Option<[u8; 64]> {
    let mut bytes = [0; 64];
    let digit = |digit: u8| match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        _ => None,
    };
    if text.len() != 128 {
        return None;
    }
    for (byte, [high, low]) in bytes.iter_mut().zip(text.as_bytes().as_chunks().0) {
        *byte = digit(*high)? << 4 | digit(*low)?;
    }
    Some(bytes)
}
