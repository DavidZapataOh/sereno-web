//! The key behind `sereno.user_hash`: a Secrets Manager secret of its own
//! holding 32 random bytes in standard base64, read at start and again every
//! hour so a rotated key arrives without a restart.

use std::{
    sync::{Arc, PoisonError, RwLock},
    time::Duration,
};

use aws_sdk_secretsmanager::{
    Client,
    error::{ProvideErrorMetadata as _, SdkError},
    operation::get_secret_value::GetSecretValueError,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use secrecy::SecretBox;
use telemetry::UserHasher;
use tokio::time::{sleep, timeout};
use zeroize::Zeroizing;

/// Environment variable naming the secret (its name, never its ARN).
pub const SECRET_ID_VAR: &str = "TELEMETRY_USER_HASH_KEY_SECRET_ID";
const REFRESH_INTERVAL: Duration = Duration::from_hours(1);
const FIRST_RETRY: Duration = Duration::from_secs(30);
const MAX_RETRY: Duration = Duration::from_mins(5);
/// Bounds one read, so a hung call cannot stop the rotation.
const READ_TIMEOUT: Duration = Duration::from_secs(10);

/// The hasher every request shares. It is empty until the key is first read,
/// and until then `sereno.user_hash` is left out.
#[derive(Clone, Debug, Default)]
pub struct SharedUserHasher(Arc<RwLock<Option<Arc<UserHasher>>>>);

impl SharedUserHasher {
    #[must_use]
    pub fn get(&self) -> Option<Arc<UserHasher>> {
        // Writers only swap a pointer, so a poisoned lock still holds a whole value.
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn replace(&self, hasher: UserHasher) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(hasher));
    }
}

/// Messages never include key material.
#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error("cannot read the secret")]
    Read(#[source] Box<SdkError<GetSecretValueError>>),
    #[error("the secret has no string value")]
    NotAString,
    #[error("the secret is not 32 bytes in standard base64")]
    Malformed,
    #[error("the read timed out")]
    TimedOut,
}

impl KeyError {
    /// What went wrong, as a code safe to log: the AWS error code for a
    /// service error, the failure class otherwise.
    fn kind(&self) -> &str {
        match self {
            Self::Read(error) => match error.as_ref() {
                SdkError::ServiceError(_) => error.code().unwrap_or("ServiceError"),
                SdkError::ConstructionFailure(_) => "ConstructionFailure",
                SdkError::TimeoutError(_) => "TimeoutError",
                SdkError::DispatchFailure(_) => "DispatchFailure",
                SdkError::ResponseError(_) => "ResponseError",
                _ => "Unknown",
            },
            Self::NotAString => "NotAString",
            Self::Malformed => "Malformed",
            Self::TimedOut => "TimedOut",
        }
    }
}

/// Reads the key now and every hour after, for as long as the process runs.
/// A failed read keeps the key already loaded, so it never stops a request.
pub async fn keep_fresh(hasher: SharedUserHasher, secret_id: String) {
    let client = Client::new(&aws_config::load_from_env().await);
    refresh(&hasher, || read(&client, &secret_id)).await;
}

/// The schedule of [`keep_fresh`], apart from Secrets Manager. Until the
/// first key arrives (the instance role not ready yet, a throttled call, the
/// secret not created yet) it retries sooner, backing off from
/// [`FIRST_RETRY`] to [`MAX_RETRY`]; once a key is loaded it reads hourly.
async fn refresh<F, R>(hasher: &SharedUserHasher, mut read: R)
where
    R: FnMut() -> F,
    F: Future<Output = Result<UserHasher, KeyError>>,
{
    let mut retry = FIRST_RETRY;
    loop {
        let result = timeout(READ_TIMEOUT, read())
            .await
            .unwrap_or(Err(KeyError::TimedOut));
        let wait = match result {
            Ok(key) => {
                hasher.replace(key);
                REFRESH_INTERVAL
            }
            Err(error) => {
                tracing::warn!(
                    error.kind = error.kind(),
                    "cannot load the user hash key; keeping the previous one"
                );
                if hasher.get().is_some() {
                    REFRESH_INTERVAL
                } else {
                    let wait = retry;
                    retry = (retry * 2).min(MAX_RETRY);
                    wait
                }
            }
        };
        sleep(wait).await;
    }
}

async fn read(client: &Client, secret_id: &str) -> Result<UserHasher, KeyError> {
    let mut output = client
        .get_secret_value()
        .secret_id(secret_id)
        .send()
        .await
        .map_err(|error| KeyError::Read(Box::new(error)))?;
    let value = Zeroizing::new(output.secret_string.take().ok_or(KeyError::NotAString)?);
    decode(&value)
}

fn decode(value: &str) -> Result<UserHasher, KeyError> {
    let bytes = Zeroizing::new(
        STANDARD
            .decode(value.trim())
            .map_err(|_| KeyError::Malformed)?,
    );
    if bytes.len() != 32 {
        return Err(KeyError::Malformed);
    }
    Ok(UserHasher::new(SecretBox::init_with_mut(
        |key: &mut [u8; 32]| key.copy_from_slice(&bytes),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hasher_from(bytes: [u8; 32]) -> UserHasher {
        UserHasher::new(SecretBox::new(Box::new(bytes)))
    }

    fn same_key(a: &UserHasher, b: &UserHasher) -> bool {
        a.hash_provider_id("wamid.x") == b.hash_provider_id("wamid.x")
    }

    #[test]
    fn decodes_32_base64_bytes_with_surrounding_whitespace() {
        let key: [u8; 32] = std::array::from_fn(|i| u8::try_from(i).unwrap());
        let hasher = decode(&format!(" {}\n", STANDARD.encode(key))).unwrap();
        assert!(same_key(&hasher, &hasher_from(key)));
    }

    #[test]
    fn rejects_keys_that_are_not_32_bytes_of_base64() {
        for value in [
            STANDARD.encode([7; 31]),
            STANDARD.encode([7; 33]),
            String::new(),
            "not base64!".repeat(4),
        ] {
            assert!(
                matches!(decode(&value), Err(KeyError::Malformed)),
                "{value:?}"
            );
        }
    }

    #[test]
    fn shared_hasher_is_empty_until_the_key_arrives_and_follows_rotation() {
        let shared = SharedUserHasher::default();
        assert!(shared.get().is_none());

        shared.replace(hasher_from([1; 32]));
        assert!(same_key(&shared.get().unwrap(), &hasher_from([1; 32])));

        shared.replace(hasher_from([2; 32]));
        assert!(same_key(&shared.get().unwrap(), &hasher_from([2; 32])));
    }

    #[tokio::test(start_paused = true)]
    async fn retries_with_backoff_until_the_first_key_then_reads_hourly() {
        let shared = SharedUserHasher::default();
        let start = tokio::time::Instant::now();
        let mut calls = Vec::new();
        let schedule = refresh(&shared, || {
            calls.push(start.elapsed().as_secs());
            let attempt = calls.len();
            async move {
                match attempt {
                    // A hung call is cut off by the read timeout.
                    1 => std::future::pending().await,
                    7 => Ok(hasher_from([1; 32])),
                    _ => Err(KeyError::NotAString),
                }
            }
        });
        let _ = timeout(Duration::from_mins(150), schedule).await;

        assert_eq!(
            calls,
            // 10 s timeout, then 30, 60, 120, 240, 300, 300 s until the key
            // loads, then hourly even though the next reads fail.
            [0, 40, 100, 220, 460, 760, 1060, 4660, 8260]
        );
        assert!(same_key(&shared.get().unwrap(), &hasher_from([1; 32])));
    }
}
