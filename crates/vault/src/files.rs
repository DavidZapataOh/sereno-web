//! The files people give, each encrypted under the key of its person.

use std::time::Duration;

use aws_sdk_s3::{Client, config::timeout::TimeoutConfig, primitives::ByteStream};
use common::UserId;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{Entity, Place, Vault, VaultError};

/// The largest file taken: it is encrypted whole, in memory.
pub const MAX_FILE_BYTES: usize = 25 * 1024 * 1024;

/// Keeps files in a bucket, by the id of their document.
#[derive(Clone)]
pub struct Files {
    s3: Client,
    bucket: String,
    vault: Vault,
}

impl Files {
    #[must_use]
    pub fn new(s3: &Client, bucket: String, vault: Vault) -> Self {
        let patience = TimeoutConfig::builder()
            .operation_attempt_timeout(Duration::from_secs(15))
            .operation_timeout(Duration::from_secs(40))
            .build();
        let s3 = s3.config().to_builder().timeout_config(patience);
        Self {
            s3: Client::from_conf(s3.build()),
            bucket,
            vault,
        }
    }

    /// Saves a file, before the row that tells about it: a row without its file
    /// would be a promise, and a file without its row is only space.
    ///
    /// # Errors
    ///
    /// Returns an error when the file is too large, the person has no key, or
    /// AWS cannot be reached.
    pub async fn put(&self, user: UserId, document: Uuid, file: Vec<u8>) -> Result<(), VaultError> {
        if file.len() > MAX_FILE_BYTES {
            return Err(VaultError::TooLarge);
        }
        let sealed = self.vault.seal_bytes(&place(user, document), file).await?;
        self.s3
            .put_object()
            .bucket(&self.bucket)
            .key(key(document))
            .body(ByteStream::from(sealed))
            .send()
            .await
            .map_err(VaultError::unavailable)?;
        Ok(())
    }

    /// # Errors
    ///
    /// Returns [`VaultError::Missing`] when there is no such file, and the same
    /// as [`Vault::open`] otherwise.
    pub async fn get(
        &self,
        user: UserId,
        document: Uuid,
    ) -> Result<Zeroizing<Vec<u8>>, VaultError> {
        let found = self
            .s3
            .get_object()
            .bucket(&self.bucket)
            .key(key(document))
            .send()
            .await
            .map_err(|error| match error.as_service_error() {
                Some(service) if service.is_no_such_key() => VaultError::Missing,
                _ => VaultError::unavailable(error),
            })?;
        let sealed = found.body.collect().await;
        let sealed = sealed.map_err(VaultError::unavailable)?.to_vec();
        self.vault.open_bytes(&place(user, document), sealed).await
    }

    /// Nobody finds the file from then on. The bucket keeps what it was for 35
    /// days, and so does its copy in the other region.
    ///
    /// # Errors
    ///
    /// Returns an error when AWS cannot be reached. A file that is not there is
    /// none.
    pub async fn remove(&self, document: Uuid) -> Result<(), VaultError> {
        self.s3
            .delete_object()
            .bucket(&self.bucket)
            .key(key(document))
            .send()
            .await
            .map_err(VaultError::unavailable)?;
        Ok(())
    }
}

const fn place(user: UserId, document: Uuid) -> Place {
    Place {
        user,
        entity: Entity::File,
        row: document,
    }
}

fn key(document: Uuid) -> String {
    format!("documents/{document}")
}
