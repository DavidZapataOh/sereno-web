use std::{collections::HashMap, sync::Arc, time::Duration};

use aws_esdk::key_store::{
    client::Client as KeyStore,
    types::{KmsConfiguration, key_store_config::KeyStoreConfig as Config},
};
use aws_sdk_dynamodb::{
    config::{
        ConfigBag, Intercept, RuntimeComponents,
        interceptors::BeforeSerializationInterceptorContextMut, timeout::TimeoutConfig,
    },
    operation::get_item::GetItemInput,
    types::AttributeValue,
};
use common::UserId;
use serde::{Serialize, de::DeserializeOwned};
use zeroize::Zeroizing;

use crate::{
    BoxError, DocumentKey, ReceiptSigner, VaultError,
    sealing::{Entity, Place, Sealer, USER},
};

const KEY_ID: &str = "branch-key-id";
const KIND: &str = "type";
const KMS_KEY: &str = "kms-arn";
const ACTIVE: &str = "branch:ACTIVE";

/// The id of the key that makes the fingerprints of documents. Like those that
/// sign receipts it is nobody's, and what is used of it is the other key that
/// the library makes with each, for searches.
const EVERYBODY: &str = "everybody";

fn receipts(version: u16) -> String {
    format!("receipts-{version}")
}

#[derive(Debug, Clone)]
pub struct KeyStoreConfig {
    pub table: String,
    /// Part of what authenticates every key: it can never change, even when the
    /// table is restored under another name.
    pub logical_name: String,
    /// In the region of the clients: a multi-Region key opens in any of its
    /// regions what another sealed.
    pub kms_key_arn: String,
    /// How many keys stay in memory at once. A person takes one to seal and one
    /// for each version of theirs that opened something.
    pub keys_kept: u32,
    /// How long a key is used from memory, and so how long a process may still
    /// use a destroyed one. A second at least.
    pub kept_for: Duration,
}

/// Reads the newest row always. The library does not ask for it, and a key just
/// made or renewed would seem not to be there.
#[derive(Debug)]
struct NewestRow;

impl Intercept for NewestRow {
    fn name(&self) -> &'static str {
        "NewestRow"
    }

    fn modify_before_serialization(
        &self,
        context: &mut BeforeSerializationInterceptorContextMut<'_>,
        _: &RuntimeComponents,
        _: &mut ConfigBag,
    ) -> Result<(), BoxError> {
        if let Some(input) = context.input_mut().downcast_mut::<GetItemInput>() {
            input.consistent_read = Some(true);
        }
        Ok(())
    }
}

/// The table of keys, seen through the library and directly.
#[derive(Clone)]
struct Store {
    keys: KeyStore,
    dynamodb: aws_sdk_dynamodb::Client,
    table: Arc<str>,
    kms_key_arn: Arc<str>,
}

impl Store {
    fn new(
        kms: &aws_sdk_kms::Client,
        dynamodb: &aws_sdk_dynamodb::Client,
        config: &KeyStoreConfig,
    ) -> Result<Self, BoxError> {
        let kms = kms.config().to_builder().timeout_config(patience());
        let kms = aws_sdk_kms::Client::from_conf(kms.build());
        let dynamodb = dynamodb
            .config()
            .to_builder()
            .timeout_config(patience())
            .interceptor(NewestRow)
            .build();
        let dynamodb = aws_sdk_dynamodb::Client::from_conf(dynamodb);
        let library = Config::builder()
            .kms_client(kms)
            .ddb_client(dynamodb.clone())
            .ddb_table_name(config.table.as_str())
            .logical_key_store_name(config.logical_name.as_str())
            .kms_configuration(KmsConfiguration::KmsMrKeyArn(config.kms_key_arn.clone()))
            .build()?;
        Ok(Self {
            keys: KeyStore::from_conf(library)?,
            dynamodb,
            table: config.table.as_str().into(),
            kms_key_arn: config.kms_key_arn.as_str().into(),
        })
    }

    async fn has_key(&self, id: &str) -> Result<bool, VaultError> {
        let found = self
            .dynamodb
            .get_item()
            .table_name(&*self.table)
            .key(KEY_ID, AttributeValue::S(id.to_owned()))
            .key(KIND, AttributeValue::S(ACTIVE.to_owned()))
            .send()
            .await
            .map_err(VaultError::unavailable)?;
        let Some(row) = found.item else {
            return Ok(false);
        };
        // The library refuses the row then, as it does when there is none.
        let made_with = row.get(KMS_KEY).and_then(|arn| arn.as_s().ok());
        if !made_with.is_some_and(|arn| is_same_key(arn, &self.kms_key_arn)) {
            return Err(VaultError::unavailable("made with another KMS key"));
        }
        Ok(true)
    }
}

/// Whether both name one key, maybe in two of its regions.
fn is_same_key(one: &str, other: &str) -> bool {
    let but_region = |arn: &str| {
        let parts = arn.split(':').enumerate().filter(|(part, _)| *part != 3);
        parts.map(|(_, text)| text.to_owned()).collect::<Vec<_>>()
    };
    but_region(one) == but_region(other)
}

/// Seals and opens values. It only reads keys, never makes nor destroys them.
#[derive(Clone)]
pub struct Vault {
    sealer: Sealer,
    store: Store,
}

impl Vault {
    /// # Errors
    ///
    /// Returns an error when the configuration is not valid. It does not call
    /// AWS.
    pub async fn new(
        kms: &aws_sdk_kms::Client,
        dynamodb: &aws_sdk_dynamodb::Client,
        config: &KeyStoreConfig,
    ) -> Result<Self, BoxError> {
        if config.kept_for < Duration::from_secs(1) {
            return Err("a key is kept for a second at least".into());
        }
        let store = Store::new(kms, dynamodb, config)?;
        let sealer = Sealer::new(store.keys.clone(), config.keys_kept, config.kept_for).await?;
        Ok(Self { sealer, store })
    }

    /// # Errors
    ///
    /// Returns an error when the person has no key, the keys cannot be reached
    /// or `value` cannot be encoded.
    pub async fn seal<T: Serialize>(
        &self,
        place: &Place,
        value: &T,
    ) -> Result<Vec<u8>, VaultError> {
        let mut plaintext = Vec::new();
        ciborium::into_writer(value, &mut plaintext).map_err(|_| VaultError::Encode)?;
        self.seal_bytes(place, plaintext).await
    }

    pub(crate) async fn seal_bytes(
        &self,
        place: &Place,
        plaintext: Vec<u8>,
    ) -> Result<Vec<u8>, VaultError> {
        match self.sealer.seal(*place, plaintext).await {
            Ok(sealed) => Ok(sealed),
            Err(_) if !self.store.has_key(&place.user.to_string()).await? => Err(VaultError::NoKey),
            Err(failure) => Err(VaultError::Unavailable(failure.error)),
        }
    }

    /// # Errors
    ///
    /// Returns an error when the person has no key, `sealed` was altered or
    /// belongs to another place, or the keys cannot be reached.
    pub async fn open<T: DeserializeOwned>(
        &self,
        place: &Place,
        sealed: &[u8],
    ) -> Result<T, VaultError> {
        let plaintext = self.open_bytes(place, sealed.to_vec()).await?;
        ciborium::from_reader(plaintext.as_slice()).map_err(|_| VaultError::Decode)
    }

    pub(crate) async fn open_bytes(
        &self,
        place: &Place,
        sealed: Vec<u8>,
    ) -> Result<Zeroizing<Vec<u8>>, VaultError> {
        match self.sealer.open(*place, sealed).await {
            Ok(plaintext) => Ok(Zeroizing::new(plaintext)),
            Err(_) if !self.store.has_key(&place.user.to_string()).await? => Err(VaultError::NoKey),
            Err(failure) if failure.outage => Err(VaultError::Unavailable(failure.error)),
            Err(_) => Err(VaultError::Rejected),
        }
    }

    /// The key that tells whether a document is somebody's already. It is the
    /// same for as long as Sereno exists: read it once, when a service starts.
    ///
    /// # Errors
    ///
    /// Returns [`VaultError::NoKey`] until [`KeyAdmin::create_document_key`] has
    /// made it, and another error when the keys cannot be reached.
    pub async fn document_key(&self) -> Result<DocumentKey, VaultError> {
        let secret = self.common_secret(EVERYBODY).await?;
        Ok(DocumentKey::new(&secret))
    }

    /// What signs receipts. Read it once, when a service starts.
    ///
    /// # Errors
    ///
    /// Returns [`VaultError::NoKey`] until [`KeyAdmin::create_receipt_key`] has
    /// made that version, and another error when the keys cannot be reached.
    pub async fn receipt_signer(&self, version: u16) -> Result<ReceiptSigner, VaultError> {
        let id = receipts(version);
        let secret = self.common_secret(&id).await?;
        ReceiptSigner::new(id, &secret)
    }

    async fn common_secret(&self, id: &str) -> Result<Zeroizing<[u8; 32]>, VaultError> {
        let read = self.store.keys.get_beacon_key().branch_key_identifier(id);
        let read = match read.send().await {
            Ok(read) => read,
            Err(_) if !self.store.has_key(id).await? => return Err(VaultError::NoKey),
            Err(error) => return Err(VaultError::unavailable(error)),
        };
        read.beacon_key_materials
            .and_then(|materials| materials.beacon_key)
            .and_then(|key| key.as_ref().try_into().map(Zeroizing::new).ok())
            .ok_or(VaultError::Decode)
    }

    /// Makes the key behind the fingerprints of a new person, sealed for their
    /// row in `person_key`. It is made once: with another one, all they have
    /// would look new.
    ///
    /// # Errors
    ///
    /// Returns an error when the person has no key to seal it with, or the keys
    /// cannot be reached.
    pub async fn make_fingerprint_key(&self, user: UserId) -> Result<Vec<u8>, VaultError> {
        let mut key = Zeroizing::new([0; 32]);
        aws_lc_rs::rand::fill(&mut *key).map_err(VaultError::unavailable)?;
        self.seal_bytes(&fingerprint_key(user), key.to_vec()).await
    }

    /// Opens what [`Self::make_fingerprint_key`] sealed.
    ///
    /// # Errors
    ///
    /// The same as [`Self::open`].
    pub async fn open_fingerprint_key(
        &self,
        user: UserId,
        sealed: &[u8],
    ) -> Result<Zeroizing<[u8; 32]>, VaultError> {
        let opened = self
            .open_bytes(&fingerprint_key(user), sealed.to_vec())
            .await?;
        let key = opened.as_slice().try_into();
        key.map(Zeroizing::new).map_err(|_| VaultError::Decode)
    }
}

const fn fingerprint_key(user: UserId) -> Place {
    Place {
        user,
        entity: Entity::PersonKey,
        row: *user.as_uuid(),
    }
}

fn patience() -> TimeoutConfig {
    TimeoutConfig::builder()
        .operation_attempt_timeout(Duration::from_secs(3))
        .operation_timeout(Duration::from_secs(8))
        .build()
}

fn listed(user: UserId) -> String {
    format!("destroyed-keys/{user}")
}

/// Makes, renews and destroys keys. On the KMS key it needs
/// `GenerateDataKeyWithoutPlaintext`, `ReEncryptFrom` and `ReEncryptTo`; on the
/// table, `GetItem`, `PutItem`, `ConditionCheckItem`, `Query` and `DeleteItem`;
/// on the bucket, `ListBucket`, `PutObject` under `destroyed-keys/`, and
/// `GenerateDataKey` on the KMS key that encrypts it.
///
/// That prefix lists whose keys were destroyed. The bucket is never restored
/// from a copy, so it still tells which keys to destroy again when the store
/// is.
#[derive(Clone)]
pub struct KeyAdmin {
    store: Store,
    s3: aws_sdk_s3::Client,
    bucket: String,
}

impl KeyAdmin {
    /// # Errors
    ///
    /// Returns an error when the configuration is not valid. It does not call
    /// AWS.
    pub fn new(
        kms: &aws_sdk_kms::Client,
        dynamodb: &aws_sdk_dynamodb::Client,
        s3: &aws_sdk_s3::Client,
        bucket: String,
        config: &KeyStoreConfig,
    ) -> Result<Self, BoxError> {
        let s3 = s3.config().to_builder().timeout_config(patience());
        Ok(Self {
            store: Store::new(kms, dynamodb, config)?,
            s3: aws_sdk_s3::Client::from_conf(s3.build()),
            bucket,
        })
    }

    /// Makes the person's key, unless they already have one.
    ///
    /// # Errors
    ///
    /// Returns [`VaultError::Destroyed`] for somebody whose key was destroyed: a
    /// process that still had the old one would seal with it, and nobody could
    /// open that later. Any other error when AWS cannot be reached.
    pub async fn create(&self, user: UserId) -> Result<(), VaultError> {
        // A creation cut short may have left them a key.
        if self.is_listed(user).await? {
            self.delete_all(user).await?;
            return Err(VaultError::Destroyed);
        }
        self.make(&user.to_string()).await?;
        // Destroyed meanwhile: from here on, whoever destroys it finds this key.
        if self.is_listed(user).await? {
            self.delete_all(user).await?;
            return Err(VaultError::Destroyed);
        }
        Ok(())
    }

    /// Makes the key of [`Vault::document_key`], unless there is one. Once, when
    /// the store is new, and never in one where it is missing: with another,
    /// nobody's document would be known again.
    ///
    /// # Errors
    ///
    /// Returns an error when the store cannot be reached.
    pub async fn create_document_key(&self) -> Result<(), VaultError> {
        self.make(EVERYBODY).await
    }

    /// Makes that version of the key of [`Vault::receipt_signer`], unless there
    /// is one. A new version when the last may be known to somebody else; the
    /// receipts of before are still checked with their own. Never one that was
    /// made and is missing: it would be another key under the same name, and the
    /// receipts of the first would seem forged.
    ///
    /// # Errors
    ///
    /// Returns an error when the store cannot be reached.
    pub async fn create_receipt_key(&self, version: u16) -> Result<(), VaultError> {
        self.make(&receipts(version)).await
    }

    async fn make(&self, id: &str) -> Result<(), VaultError> {
        // A chosen id must come with some context of its own.
        let context = HashMap::from([(USER.to_owned(), id.to_owned())]);
        let create = self
            .store
            .keys
            .create_key()
            .branch_key_identifier(id)
            .encryption_context(context);
        match create.send().await {
            Err(error) if !self.store.has_key(id).await? => Err(VaultError::unavailable(error)),
            _ => Ok(()),
        }
    }

    /// Seals under a new version from now on. What was sealed before still
    /// opens.
    ///
    /// # Errors
    ///
    /// Returns an error when they have no key or the store cannot be reached.
    pub async fn renew(&self, user: UserId) -> Result<(), VaultError> {
        let renew = self
            .store
            .keys
            .version_key()
            .branch_key_identifier(user.to_string());
        match renew.send().await {
            Ok(_) => Ok(()),
            Err(_) if !self.store.has_key(&user.to_string()).await? => Err(VaultError::NoKey),
            Err(error) => Err(VaultError::unavailable(error)),
        }
    }

    /// Lists the person as destroyed, then destroys every version of their key
    /// and returns how many rows of the store it took. A process that had it in
    /// memory stops using it after [`KeyStoreConfig::kept_for`]; the store's own
    /// backups keep it until they expire.
    ///
    /// # Errors
    ///
    /// Returns an error when AWS cannot be reached. Without the list nothing is
    /// destroyed; calling it again destroys what was left.
    pub async fn destroy(&self, user: UserId) -> Result<usize, VaultError> {
        self.s3
            .put_object()
            .bucket(&self.bucket)
            .key(listed(user))
            .send()
            .await
            .map_err(VaultError::unavailable)?;
        self.delete_all(user).await
    }

    /// Asks for the list, not for the object: a bucket that is not there would
    /// answer the same as a person who is not listed.
    async fn is_listed(&self, user: UserId) -> Result<bool, VaultError> {
        let name = listed(user);
        let found = self
            .s3
            .list_objects_v2()
            .bucket(&self.bucket)
            .prefix(&name)
            .max_keys(1)
            .send()
            .await
            .map_err(VaultError::unavailable)?;
        Ok(found
            .contents()
            .iter()
            .any(|object| object.key() == Some(&name)))
    }

    async fn delete_all(&self, user: UserId) -> Result<usize, VaultError> {
        let id = AttributeValue::S(user.to_string());
        let mut destroyed = 0;
        // Until nothing is left: a renewal may add a version meanwhile, but not
        // once the active key is gone, and it comes before its versions.
        loop {
            let left = self
                .store
                .dynamodb
                .query()
                .table_name(&*self.store.table)
                .key_condition_expression("#id = :id")
                .expression_attribute_names("#id", KEY_ID)
                .expression_attribute_values(":id", id.clone())
                .consistent_read(true)
                .send()
                .await
                .map_err(VaultError::unavailable)?;
            if left.items().is_empty() {
                return Ok(destroyed);
            }
            let kinds = left
                .items()
                .iter()
                .filter_map(|item| item.get(KIND)?.as_s().ok());
            for kind in kinds {
                destroyed += usize::from(self.delete(&id, kind).await?);
            }
        }
    }

    async fn delete(&self, id: &AttributeValue, kind: &str) -> Result<bool, VaultError> {
        let deleted = self
            .store
            .dynamodb
            .delete_item()
            .table_name(&*self.store.table)
            .key(KEY_ID, id.clone())
            .key(KIND, AttributeValue::S(kind.to_owned()))
            .return_values(aws_sdk_dynamodb::types::ReturnValue::AllOld)
            .send()
            .await
            .map_err(VaultError::unavailable)?;
        Ok(deleted.attributes.is_some())
    }
}
