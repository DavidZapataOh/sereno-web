//! AES-256-GCM payload codec, following the encryption codec convention of Temporal's samples:
//! the whole serialized payload is encrypted and marked `binary/encrypted` with its key id.

use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Generate},
};
use futures::{FutureExt, future::BoxFuture};
use prost::Message;
use std::collections::HashMap;
use temporalio_common::{
    data_converters::{PayloadCodec, PayloadConversionError, SerializationContextData},
    protos::temporal::api::common::v1::Payload,
};
use zeroize::Zeroizing;

const ENCODING_KEY: &str = "encoding";
const ENCRYPTED_ENCODING: &[u8] = b"binary/encrypted";
const KEY_ID_KEY: &str = "encryption-key-id";
const NONCE_LEN: usize = 12;

/// Errors carry no payload bytes, so a failed decode never leaks plaintext into logs.
#[derive(Debug, thiserror::Error)]
pub enum CodecError {
    #[error("payload was encrypted with an unknown key id")]
    UnknownKeyId,
    #[error("encrypted payload is malformed")]
    Malformed,
    #[error("encrypted payload failed authentication")]
    Authentication,
    #[error("payload encryption failed")]
    Encryption,
}

impl From<CodecError> for PayloadConversionError {
    fn from(error: CodecError) -> Self {
        Self::EncodingError(Box::new(error))
    }
}

pub struct AesGcmCodec {
    cipher: Aes256Gcm,
    key_id: String,
}

impl AesGcmCodec {
    #[must_use]
    #[allow(
        clippy::needless_pass_by_value,
        reason = "owning the key means the caller's copy is wiped when this returns"
    )]
    pub fn new(key: Zeroizing<[u8; 32]>, key_id: String) -> Self {
        Self {
            cipher: Aes256Gcm::new(&(*key).into()),
            key_id,
        }
    }

    fn encrypt(&self, payload: &Payload) -> Result<Payload, CodecError> {
        let plaintext = Zeroizing::new(payload.encode_to_vec());
        let nonce = Nonce::try_generate().map_err(|_| CodecError::Encryption)?;
        let ciphertext = self
            .cipher
            .encrypt(&nonce, plaintext.as_slice())
            .map_err(|_| CodecError::Encryption)?;
        let mut data = Vec::with_capacity(NONCE_LEN + ciphertext.len());
        data.extend_from_slice(&nonce);
        data.extend_from_slice(&ciphertext);
        Ok(Payload {
            metadata: HashMap::from([
                (ENCODING_KEY.to_owned(), ENCRYPTED_ENCODING.to_vec()),
                (KEY_ID_KEY.to_owned(), self.key_id.as_bytes().to_vec()),
            ]),
            data,
            external_payloads: vec![],
        })
    }

    fn decrypt(&self, payload: Payload) -> Result<Payload, CodecError> {
        if payload.metadata.get(ENCODING_KEY).map(Vec::as_slice) != Some(ENCRYPTED_ENCODING) {
            return Ok(payload);
        }
        if payload.metadata.get(KEY_ID_KEY).map(Vec::as_slice) != Some(self.key_id.as_bytes()) {
            return Err(CodecError::UnknownKeyId);
        }
        let (nonce, ciphertext) = payload
            .data
            .split_at_checked(NONCE_LEN)
            .ok_or(CodecError::Malformed)?;
        let nonce = Nonce::try_from(nonce).map_err(|_| CodecError::Malformed)?;
        let plaintext = Zeroizing::new(
            self.cipher
                .decrypt(&nonce, ciphertext)
                .map_err(|_| CodecError::Authentication)?,
        );
        Payload::decode(plaintext.as_slice()).map_err(|_| CodecError::Malformed)
    }
}

impl PayloadCodec for AesGcmCodec {
    fn encode(
        &self,
        _: &SerializationContextData,
        payloads: Vec<Payload>,
    ) -> BoxFuture<'static, Result<Vec<Payload>, PayloadConversionError>> {
        let encoded = payloads
            .iter()
            .map(|payload| self.encrypt(payload).map_err(Into::into))
            .collect();
        async move { encoded }.boxed()
    }

    fn decode(
        &self,
        _: &SerializationContextData,
        payloads: Vec<Payload>,
    ) -> BoxFuture<'static, Result<Vec<Payload>, PayloadConversionError>> {
        let decoded = payloads
            .into_iter()
            .map(|payload| self.decrypt(payload).map_err(Into::into))
            .collect();
        async move { decoded }.boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use temporalio_common::{
        data_converters::{PayloadCodec, SerializationContextData},
        protos::temporal::api::common::v1::Payload,
    };
    use zeroize::Zeroizing;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn codec(key: u8) -> AesGcmCodec {
        AesGcmCodec::new(
            Zeroizing::new([key; 32]),
            "sereno/test/codec-key".to_owned(),
        )
    }

    fn json_payload() -> Payload {
        Payload {
            metadata: [("encoding".to_owned(), b"json/plain".to_vec())].into(),
            data: br#"{"message":"ping"}"#.to_vec(),
            external_payloads: vec![],
        }
    }

    fn with_key_id(mut payloads: Vec<Payload>, key_id: &str) -> Vec<Payload> {
        for payload in &mut payloads {
            payload
                .metadata
                .insert("encryption-key-id".to_owned(), key_id.as_bytes().to_vec());
        }
        payloads
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack
            .windows(needle.len())
            .any(|window| window == needle)
    }

    async fn encode(codec: &AesGcmCodec, payloads: Vec<Payload>) -> Vec<Payload> {
        codec
            .encode(&SerializationContextData::None, payloads)
            .await
            .expect("encode")
    }

    #[tokio::test]
    async fn encode_then_decode_round_trips() -> TestResult {
        let codec = codec(7);
        let payloads = vec![json_payload()];
        let encoded = encode(&codec, payloads.clone()).await;
        assert_eq!(
            codec
                .decode(&SerializationContextData::None, encoded)
                .await?,
            payloads
        );
        Ok(())
    }

    #[tokio::test]
    async fn encoded_payload_hides_plaintext() {
        let encoded = encode(&codec(7), vec![json_payload()]).await;
        assert!(!contains(&encoded[0].data, b"ping"));
        assert!(!contains(&encoded[0].data, b"json/plain"));
    }

    #[tokio::test]
    async fn encoded_metadata_marks_encrypted_with_key_id() {
        let encoded = encode(&codec(7), vec![json_payload()]).await;
        assert_eq!(encoded[0].metadata["encoding"], b"binary/encrypted");
        assert_eq!(
            encoded[0].metadata["encryption-key-id"],
            b"sereno/test/codec-key"
        );
    }

    #[tokio::test]
    async fn decode_passes_through_unencrypted_payload() -> TestResult {
        let decoded = codec(7)
            .decode(&SerializationContextData::None, vec![json_payload()])
            .await?;
        assert_eq!(decoded, vec![json_payload()]);
        Ok(())
    }

    #[tokio::test]
    async fn decode_with_wrong_key_fails_without_panic() {
        let encoded = encode(&codec(7), vec![json_payload()]).await;
        let error = codec(8)
            .decode(&SerializationContextData::None, encoded)
            .await
            .expect_err("wrong key must not decrypt");
        assert!(!error.to_string().contains("ping"));
    }

    #[tokio::test]
    async fn decode_rejects_unknown_key_id() {
        let codec = codec(7);
        let encoded = with_key_id(
            encode(&codec, vec![json_payload()]).await,
            "sereno/test/other-key",
        );
        assert!(
            codec
                .decode(&SerializationContextData::None, encoded)
                .await
                .is_err()
        );
    }
}
