use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};

use crate::VaultError;

/// Signs the receipts of what Sereno works out, with Ed25519. Its secret is in
/// memory: whoever takes over the service could take it, and then the next
/// version signs from there on.
pub struct ReceiptSigner {
    id: String,
    pair: Ed25519KeyPair,
}

impl ReceiptSigner {
    pub(crate) fn new(id: String, secret: &[u8; 32]) -> Result<Self, VaultError> {
        let pair = Ed25519KeyPair::from_seed_unchecked(secret).map_err(|_| VaultError::Decode)?;
        Ok(Self { id, pair })
    }

    /// The name that goes in every receipt, to know what to check it with.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// What checks its receipts, and is no secret. Keep it outside the key store:
    /// with it, they can be checked even if the store is lost.
    ///
    /// # Panics
    ///
    /// Never: a public key of Ed25519 has 32 bytes.
    #[must_use]
    pub fn public_key(&self) -> [u8; 32] {
        let public = self.pair.public_key().as_ref();
        public.try_into().expect("32 bytes")
    }

    /// # Panics
    ///
    /// Never: a signature of Ed25519 has 64 bytes.
    #[must_use]
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        let signature = self.pair.sign(message);
        signature.as_ref().try_into().expect("64 bytes")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes<const N: usize>(hexadecimal: &str) -> [u8; N] {
        std::array::from_fn(|i| {
            u8::from_str_radix(&hexadecimal[2 * i..2 * i + 2], 16).expect("a byte")
        })
    }

    /// The third test of <https://www.rfc-editor.org/rfc/rfc8032#section-7.1>.
    #[test]
    fn it_signs_as_the_standard_says() {
        let secret = bytes("c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7");
        let signer = ReceiptSigner::new("receipts-1".to_owned(), &secret).expect("a signer");
        assert_eq!(
            signer.public_key(),
            bytes("fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025")
        );
        assert_eq!(
            signer.sign(&[0xaf, 0x82]),
            bytes(concat!(
                "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac",
                "18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a"
            ))
        );
    }
}
