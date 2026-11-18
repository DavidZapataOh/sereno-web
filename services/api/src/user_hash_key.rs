//! The key behind `sereno.user_hash`: a Secrets Manager secret of its own
//! holding 32 random bytes in standard base64, read at start and again every
//! hour so a rotated key arrives without a restart.

use std::{
    sync::{Arc, PoisonError, RwLock},
    time::Duration,
};

use aws_sdk_secretsmanager::{
    Client,
    error::{DisplayErrorContext, SdkError},
    operation::get_secret_value::GetSecretValueError,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use secrecy::SecretBox;
use telemetry::UserHasher;
use tokio::time::{MissedTickBehavior, interval};
use zeroize::Zeroizing;

/// Environment variable naming the secret (its name, never its ARN).
pub const SECRET_ID_VAR: &str = "TELEMETRY_USER_HASH_KEY_SECRET_ID";
const REFRESH_INTERVAL: Duration = Duration::from_hours(1);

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
}

/// Reads the key now and every hour after, for as long as the process runs.
/// A failed read keeps the key already loaded, so it never stops a request.
pub async fn keep_fresh(hasher: SharedUserHasher, secret_id: String) {
    let client = Client::new(&aws_config::load_from_env().await);
    let mut ticks = interval(REFRESH_INTERVAL);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        match read(&client, &secret_id).await {
            Ok(key) => hasher.replace(key),
            Err(KeyError::Read(error)) => tracing::warn!(
                secret_id,
                error = %DisplayErrorContext(&error),
                "cannot read the user hash key; keeping the previous one"
            ),
            Err(error) => tracing::warn!(
                secret_id,
                %error,
                "invalid user hash key; keeping the previous one"
            ),
        }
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
}
