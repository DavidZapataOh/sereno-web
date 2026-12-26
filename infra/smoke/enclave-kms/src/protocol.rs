use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use zeroize::Zeroizing;

use crate::SmokeError;

/// CID of the parent instance as seen from the enclave.
pub const HOST_CID: u32 = 3;
/// vsock port where the host hands the request to the enclave.
pub const CONTROL_PORT: u32 = 7000;
/// vsock port where `vsock-proxy` forwards to the regional KMS endpoint.
pub const KMS_PROXY_PORT: u32 = 8000;

const LENGTH_PREFIX: usize = 4;
const MAX_FRAME_BYTES: usize = 1 << 20;

/// Everything the enclave needs to ask KMS for a data key.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct EnclaveRequest {
    pub region: String,
    pub key_id: String,
    pub credentials: TransferredCredentials,
    pub bench_records: u32,
}

/// Temporary credentials of the host role, lent to the enclave.
#[derive(PartialEq, Serialize, Deserialize)]
pub struct TransferredCredentials {
    pub access_key_id: String,
    pub secret_access_key: Zeroizing<String>,
    pub session_token: Zeroizing<String>,
}

impl fmt::Debug for TransferredCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TransferredCredentials")
            .field("access_key_id", &self.access_key_id)
            .field("secret_access_key", &"<redacted>")
            .field("session_token", &"<redacted>")
            .finish()
    }
}

/// Encodes `value` as a big-endian `u32` length prefix followed by JSON.
///
/// # Errors
/// [`SmokeError::Frame`] if `value` does not serialize or exceeds the frame limit.
pub fn encode_frame(value: &impl Serialize) -> Result<Vec<u8>, SmokeError> {
    let body =
        Zeroizing::new(serde_json::to_vec(value).map_err(|e| SmokeError::Frame(e.to_string()))?);
    let length = u32::try_from(body.len())
        .ok()
        .filter(|_| body.len() <= MAX_FRAME_BYTES)
        .ok_or_else(|| SmokeError::Frame(format!("{} bytes exceed the frame limit", body.len())))?;
    let mut frame = Vec::with_capacity(LENGTH_PREFIX + body.len());
    frame.extend_from_slice(&length.to_be_bytes());
    frame.extend_from_slice(&body);
    Ok(frame)
}

/// Decodes one frame from the start of `bytes`, returning the value and the
/// number of bytes consumed.
///
/// # Errors
/// [`SmokeError::Frame`] if the frame is truncated, too large or not valid JSON for `T`.
pub fn decode_frame<T: DeserializeOwned>(bytes: &[u8]) -> Result<(T, usize), SmokeError> {
    let prefix: [u8; LENGTH_PREFIX] = bytes
        .get(..LENGTH_PREFIX)
        .and_then(|prefix| prefix.try_into().ok())
        .ok_or_else(|| SmokeError::Frame("truncated length prefix".to_owned()))?;
    let length = body_length(prefix)?;
    let body = bytes
        .get(LENGTH_PREFIX..LENGTH_PREFIX + length)
        .ok_or_else(|| SmokeError::Frame(format!("truncated body: expected {length} bytes")))?;
    let value = serde_json::from_slice(body).map_err(|e| SmokeError::Frame(e.to_string()))?;
    Ok((value, LENGTH_PREFIX + length))
}

/// Writes one frame to `stream`.
///
/// # Errors
/// [`SmokeError::Frame`] on encoding failure, [`SmokeError::Io`] on write failure.
pub async fn write_frame(
    stream: &mut (impl AsyncWrite + Unpin),
    value: &impl Serialize,
) -> Result<(), SmokeError> {
    let frame = Zeroizing::new(encode_frame(value)?);
    stream.write_all(&frame).await?;
    stream.flush().await?;
    Ok(())
}

/// Reads one frame from `stream`.
///
/// # Errors
/// [`SmokeError::Io`] on read failure, [`SmokeError::Frame`] on a malformed frame.
pub async fn read_frame<T: DeserializeOwned>(
    stream: &mut (impl AsyncRead + Unpin),
) -> Result<T, SmokeError> {
    let mut prefix = [0_u8; LENGTH_PREFIX];
    stream.read_exact(&mut prefix).await?;
    let length = body_length(prefix)?;
    let mut frame = Zeroizing::new(vec![0_u8; LENGTH_PREFIX + length]);
    frame[..LENGTH_PREFIX].copy_from_slice(&prefix);
    stream.read_exact(&mut frame[LENGTH_PREFIX..]).await?;
    decode_frame(&frame).map(|(value, _)| value)
}

fn body_length(prefix: [u8; LENGTH_PREFIX]) -> Result<usize, SmokeError> {
    usize::try_from(u32::from_be_bytes(prefix))
        .ok()
        .filter(|length| *length <= MAX_FRAME_BYTES)
        .ok_or_else(|| SmokeError::Frame("frame exceeds the size limit".to_owned()))
}
