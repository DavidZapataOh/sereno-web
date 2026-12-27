use std::{collections::HashMap, sync::Arc, time::Duration};

use aws_esdk::{
    key_store::{
        client::Client as KeyStore,
        types::{KmsConfiguration, key_store_config::KeyStoreConfig as Config},
    },
    material_providers::{
        operation::get_branch_key_id::{GetBranchKeyIdInput, GetBranchKeyIdOutput},
        types::{
            CacheType, DefaultCache, branch_key_id_supplier::BranchKeyIdSupplier,
            error::Error as MaterialsError,
        },
    },
};
use aws_sdk_dynamodb::types::AttributeValue;
use common::UserId;
use serde::{Serialize, de::DeserializeOwned};

use crate::{
    BoxError, VaultError,
    sealing::{Place, Sealer, USER, material_providers},
};

const KEY_ID: &str = "branch-key-id";
const KIND: &str = "type";
const ACTIVE: &str = "branch:ACTIVE";

#[derive(Debug, Clone)]
pub struct KeyStoreConfig {
    pub table: String,
    /// Part of what authenticates every key: it can never change, even when the
    /// table is restored under another name.
    pub logical_name: String,
    pub kms_key_arn: String,
    /// How many people's keys stay in memory at once.
    pub people_kept: u32,
    /// How long a key stays in memory, and so how long a process may still open
    /// what a destroyed key sealed.
    pub kept_for: Duration,
}

/// The table of keys, seen through the library and directly.
#[derive(Clone)]
struct Store {
    keys: KeyStore,
    dynamodb: aws_sdk_dynamodb::Client,
    table: Arc<str>,
}

impl Store {
    fn new(
        kms: aws_sdk_kms::Client,
        dynamodb: aws_sdk_dynamodb::Client,
        config: &KeyStoreConfig,
    ) -> Result<Self, BoxError> {
        let library = Config::builder()
            .kms_client(kms)
            .ddb_client(dynamodb.clone())
            .ddb_table_name(config.table.as_str())
            .logical_key_store_name(config.logical_name.as_str())
            .kms_configuration(KmsConfiguration::KmsKeyArn(config.kms_key_arn.clone()))
            .build()?;
        Ok(Self {
            keys: KeyStore::from_conf(library)?,
            dynamodb,
            table: config.table.as_str().into(),
        })
    }

    async fn has_key(&self, user: UserId) -> Result<bool, VaultError> {
        let found = self
            .dynamodb
            .get_item()
            .table_name(&*self.table)
            .key(KEY_ID, AttributeValue::S(user.to_string()))
            .key(KIND, AttributeValue::S(ACTIVE.to_owned()))
            .consistent_read(true)
            .send()
            .await
            .map_err(VaultError::unavailable)?;
        Ok(found.item.is_some())
    }
}

struct KeyOfTheUser;

impl BranchKeyIdSupplier for KeyOfTheUser {
    fn get_branch_key_id(
        &self,
        input: GetBranchKeyIdInput,
    ) -> Result<GetBranchKeyIdOutput, MaterialsError> {
        let user = input
            .encryption_context
            .and_then(|mut context| context.remove(USER));
        GetBranchKeyIdOutput::builder()
            .set_branch_key_id(user)
            .build()
            .map_err(
                |_| MaterialsError::AwsCryptographicMaterialProvidersException {
                    message: "the encryption context names no user".to_owned(),
                },
            )
    }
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
        kms: aws_sdk_kms::Client,
        dynamodb: aws_sdk_dynamodb::Client,
        config: &KeyStoreConfig,
    ) -> Result<Self, BoxError> {
        let store = Store::new(kms, dynamodb, config)?;
        let providers = material_providers()?;
        let cache = DefaultCache::builder()
            .entry_capacity(i32::try_from(config.people_kept)?)
            .build()?;
        let keyring = providers
            .create_aws_kms_hierarchical_keyring()
            .key_store(store.keys.clone())
            .branch_key_id_supplier(KeyOfTheUser)
            .ttl_seconds(i64::try_from(config.kept_for.as_secs())?)
            .cache(CacheType::Default(cache))
            .send()
            .await?;
        Ok(Self {
            sealer: Sealer::new(&providers, keyring).await?,
            store,
        })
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
        match self.sealer.seal(place, plaintext).await {
            Ok(sealed) => Ok(sealed),
            Err(error) => {
                self.check_key(place.user).await?;
                Err(VaultError::unavailable(error))
            }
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
        let mut opened = self.sealer.open(place, sealed).await;
        if opened.is_err() {
            // The library does not tell an outage from a bad message. With the
            // key known to work, a second failure is the message's.
            self.check_key(place.user).await?;
            opened = self.sealer.open(place, sealed).await;
        }
        let plaintext = opened.map_err(|_| VaultError::Rejected)?;
        ciborium::from_reader(plaintext.as_slice()).map_err(|_| VaultError::Decode)
    }

    async fn check_key(&self, user: UserId) -> Result<(), VaultError> {
        if !self.store.has_key(user).await? {
            return Err(VaultError::NoKey);
        }
        let id = user.to_string();
        let usable = self
            .store
            .keys
            .get_active_branch_key()
            .branch_key_identifier(id)
            .send();
        usable.await.map(|_| ()).map_err(VaultError::unavailable)
    }
}

/// Makes, renews and destroys keys.
#[derive(Clone)]
pub struct KeyAdmin(Store);

impl KeyAdmin {
    /// # Errors
    ///
    /// Returns an error when the configuration is not valid. It does not call
    /// AWS.
    pub fn new(
        kms: aws_sdk_kms::Client,
        dynamodb: aws_sdk_dynamodb::Client,
        config: &KeyStoreConfig,
    ) -> Result<Self, BoxError> {
        Ok(Self(Store::new(kms, dynamodb, config)?))
    }

    /// Makes the person's key, unless they already have one.
    ///
    /// # Errors
    ///
    /// Returns an error when the store cannot be reached.
    pub async fn create(&self, user: UserId) -> Result<(), VaultError> {
        let id = user.to_string();
        // A chosen id must come with some context of its own.
        let context = HashMap::from([(USER.to_owned(), id.clone())]);
        let create = self
            .0
            .keys
            .create_key()
            .branch_key_identifier(id)
            .encryption_context(context);
        match create.send().await {
            Err(error) if !self.0.has_key(user).await? => Err(VaultError::unavailable(error)),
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
            .0
            .keys
            .version_key()
            .branch_key_identifier(user.to_string());
        match renew.send().await {
            Ok(_) => Ok(()),
            Err(_) if !self.0.has_key(user).await? => Err(VaultError::NoKey),
            Err(error) => Err(VaultError::unavailable(error)),
        }
    }

    /// Destroys every version of the person's key and returns how many rows of
    /// the store it took. A process that had it in memory forgets it after
    /// [`KeyStoreConfig::kept_for`]; the store's own backups keep it until they expire.
    ///
    /// # Errors
    ///
    /// Returns an error when the store cannot be reached. Calling it again
    /// destroys what was left.
    pub async fn destroy(&self, user: UserId) -> Result<usize, VaultError> {
        let id = AttributeValue::S(user.to_string());
        let mut destroyed = 0;
        // Until nothing is left: a renewal may add a version meanwhile, but not
        // once the active key is gone, and it comes before its versions.
        loop {
            let left = self
                .0
                .dynamodb
                .query()
                .table_name(&*self.0.table)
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
            .0
            .dynamodb
            .delete_item()
            .table_name(&*self.0.table)
            .key(KEY_ID, id.clone())
            .key(KIND, AttributeValue::S(kind.to_owned()))
            .return_values(aws_sdk_dynamodb::types::ReturnValue::AllOld)
            .send()
            .await
            .map_err(VaultError::unavailable)?;
        Ok(deleted.attributes.is_some())
    }
}
