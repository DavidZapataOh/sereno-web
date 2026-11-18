use std::fmt::{self, Write};

use common::UserId;
use hmac::{Hmac, KeyInit, Mac};
use secrecy::{ExposeSecret, SecretBox};
use sha2::Sha256;

// One prefix per purpose, so the same bytes never hash alike across purposes.
const USER_ID_DOMAIN: &[u8] = b"sereno/user-id\0";
const PROVIDER_MESSAGE_ID_DOMAIN: &[u8] = b"sereno/provider-message-id\0";

/// Pseudonymises user ids with a dedicated HMAC-SHA-256 key so telemetry can
/// correlate a user's activity without carrying the id itself.
pub struct UserHasher {
    key: SecretBox<[u8; 32]>,
}

impl UserHasher {
    #[must_use]
    pub const fn new(key: SecretBox<[u8; 32]>) -> Self {
        Self { key }
    }

    /// Lowercase hex digest (64 characters) of the user id's 16 bytes.
    #[must_use]
    pub fn hash(&self, user_id: UserId) -> String {
        self.digest(USER_ID_DOMAIN, user_id.as_uuid().as_bytes())
    }

    /// Lowercase hex digest (64 characters) of an id assigned by an external
    /// provider, such as a WhatsApp message id, which can embed the user's phone.
    #[must_use]
    pub fn hash_provider_id(&self, id: &str) -> String {
        self.digest(PROVIDER_MESSAGE_ID_DOMAIN, id.as_bytes())
    }

    fn digest(&self, domain: &[u8], bytes: &[u8]) -> String {
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(self.key.expose_secret())
            .expect("HMAC accepts keys of any length");
        mac.update(domain);
        mac.update(bytes);
        mac.finalize()
            .into_bytes()
            .iter()
            .fold(String::with_capacity(64), |mut hex, byte| {
                let _ = write!(hex, "{byte:02x}");
                hex
            })
    }
}

impl fmt::Debug for UserHasher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UserHasher").finish_non_exhaustive()
    }
}
