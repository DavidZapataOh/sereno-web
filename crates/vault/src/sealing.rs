use std::{collections::HashMap, sync::Arc, time::Duration};

use aws_esdk::{
    client::Client,
    key_store::{client::Client as KeyStore, types::error::Error as KeyStoreError},
    material_providers::{
        client::Client as MaterialProviders,
        operation::get_branch_key_id::{GetBranchKeyIdInput, GetBranchKeyIdOutput},
        types::{
            CacheType, EsdkAlgorithmSuiteId, MultiThreadedCache,
            branch_key_id_supplier::BranchKeyIdSupplier,
            cryptographic_materials_cache::CryptographicMaterialsCacheRef,
            cryptographic_materials_manager::CryptographicMaterialsManagerRef,
            error::Error as MaterialsError, material_providers_config::MaterialProvidersConfig,
        },
    },
    types::{aws_encryption_sdk_config::AwsEncryptionSdkConfig, error::Error},
};
use common::UserId;
use tokio::{runtime::Handle, sync::Semaphore, task::spawn_blocking};
use uuid::Uuid;

use crate::BoxError;

pub(crate) const USER: &str = "user";
const ENTITY: &str = "entity";
const ROW: &str = "row";

/// How many calls run at once. Each holds a blocking thread, and the clients of
/// AWS need some of those too, to look up names.
const AT_ONCE: usize = 64;

/// The library goes one call deeper into the stack for each frame. With its own
/// 4 KiB, a file of 25 MiB overflows it and takes the whole process down.
const FRAME_BYTES: i64 = 1024 * 1024;

/// Whether a message starts as ours do: version 2, our suite, a message id of 32
/// bytes and no context stored. The library also goes deeper for each pair of a
/// stored context, before it checks anything, so 24 KiB made up by somebody
/// would take the process down.
/// <https://docs.aws.amazon.com/encryption-sdk/latest/developer-guide/message-format.html>
fn starts_as_ours(sealed: &[u8]) -> bool {
    sealed.starts_with(&[2, 0x04, 0x78]) && sealed.get(35..37) == Some(&[0, 0])
}

/// What kind of row a sealed value belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entity {
    Person,
    PersonKey,
    Business,
    Account,
    Contract,
    /// The row of a document, apart from its [`File`](Self::File).
    Document,
    File,
    Transaction,
    Purpose,
    Receivable,
    SourceReading,
}

impl Entity {
    // Every sealed value is bound to it: a name can never change.
    const fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::PersonKey => "person_key",
            Self::Business => "business",
            Self::Account => "account",
            Self::Contract => "contract",
            Self::Document => "document",
            Self::File => "file",
            Self::Transaction => "transaction",
            Self::Purpose => "purpose",
            Self::Receivable => "receivable",
            Self::SourceReading => "source_reading",
        }
    }
}

/// The only place where a sealed value opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub user: UserId,
    pub entity: Entity,
    pub row: Uuid,
}

impl Place {
    fn context(&self) -> HashMap<String, String> {
        HashMap::from([
            (USER.to_owned(), self.user.to_string()),
            (ENTITY.to_owned(), self.entity.as_str().to_owned()),
            (ROW.to_owned(), self.row.to_string()),
        ])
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

/// The library, called so that nobody waits for somebody else's key.
#[derive(Clone)]
pub(crate) struct Sealer {
    client: Client,
    providers: MaterialProviders,
    keys: KeyStore,
    cache: CryptographicMaterialsCacheRef,
    kept_for: i64,
    turns: Arc<Semaphore>,
}

impl Sealer {
    pub(crate) async fn new(
        keys: KeyStore,
        keys_kept: u32,
        kept_for: Duration,
    ) -> Result<Self, BoxError> {
        // Requires committing suites on both sides unless told otherwise.
        let config = AwsEncryptionSdkConfig::builder()
            .max_encrypted_data_keys(1)
            .build()?;
        let providers = MaterialProviders::from_conf(MaterialProvidersConfig::builder().build()?)?;
        // The default cache lets 20 failed fetches stop every other for 10 s.
        let cache = MultiThreadedCache::builder()
            .entry_capacity(i32::try_from(keys_kept)?)
            .build()?;
        let cache = providers
            .create_cryptographic_materials_cache()
            .cache(CacheType::MultiThreaded(cache))
            .send()
            .await?;
        Ok(Self {
            client: Client::from_conf(config)?,
            providers,
            keys,
            cache,
            kept_for: i64::try_from(kept_for.as_secs())?,
            turns: Arc::new(Semaphore::new(AT_ONCE)),
        })
    }

    /// Made for each call: the library keeps a keyring and its manager locked
    /// while it asks for a key, so sharing them would put everybody in line.
    async fn materials(&self) -> Result<CryptographicMaterialsManagerRef, Failure> {
        let keyring = self
            .providers
            .create_aws_kms_hierarchical_keyring()
            .key_store(self.keys.clone())
            .branch_key_id_supplier(KeyOfTheUser)
            .ttl_seconds(self.kept_for)
            .cache(CacheType::Shared(self.cache.clone()))
            // Keyrings share what they keep only under the same partition.
            .partition_id("vault")
            .send()
            .await?;
        let keyring_only = self
            .providers
            .create_default_cryptographic_materials_manager()
            .keyring(keyring)
            .send()
            .await?;
        // Authenticated, but not stored in the message.
        let materials = self
            .providers
            .create_required_encryption_context_cmm()
            .underlying_cmm(keyring_only)
            .required_encryption_context_keys(vec![
                USER.to_owned(),
                ENTITY.to_owned(),
                ROW.to_owned(),
            ])
            .send()
            .await?;
        Ok(materials)
    }

    pub(crate) async fn seal(&self, place: Place, plaintext: Vec<u8>) -> Result<Vec<u8>, Failure> {
        let vault = self.clone();
        self.apart(async move {
            let sealed = vault
                .client
                .encrypt()
                .plaintext(plaintext)
                .frame_length(FRAME_BYTES)
                .materials_manager(vault.materials().await?)
                .encryption_context(place.context())
                // Whoever writes also reads: a signature would protect nothing.
                .algorithm_suite_id(EsdkAlgorithmSuiteId::AlgAes256GcmHkdfSha512CommitKey)
                .send()
                .await?;
            Ok(sealed.ciphertext.map(Into::into).unwrap_or_default())
        })
        .await
    }

    pub(crate) async fn open(&self, place: Place, sealed: Vec<u8>) -> Result<Vec<u8>, Failure> {
        if !starts_as_ours(&sealed) {
            return Err(Failure {
                outage: false,
                error: "not a message of ours".into(),
            });
        }
        let vault = self.clone();
        self.apart(async move {
            let opened = vault
                .client
                .decrypt()
                .ciphertext(sealed)
                .materials_manager(vault.materials().await?)
                .encryption_context(place.context())
                .send()
                .await?;
            Ok(opened.plaintext.map(Into::into).unwrap_or_default())
        })
        .await
    }

    /// Runs `call` in a thread of its own: the library blocks the one it is in
    /// while it waits for AWS, and nothing else there could go on, not even a
    /// timeout.
    async fn apart(
        &self,
        call: impl Future<Output = Result<Vec<u8>, Failure>> + Send + 'static,
    ) -> Result<Vec<u8>, Failure> {
        let turn = Arc::clone(&self.turns).acquire_owned().await;
        let runtime = Handle::current();
        let done = spawn_blocking(move || {
            // Kept until the call ends, even when nobody waits for it anymore.
            let _turn = turn;
            runtime.block_on(call)
        });
        done.await.unwrap_or_else(|error| {
            Err(Failure {
                outage: true,
                error: error.into(),
            })
        })
    }
}

/// Why the library failed.
#[derive(Debug)]
pub(crate) struct Failure {
    /// AWS, not the message, was the reason.
    pub(crate) outage: bool,
    pub(crate) error: BoxError,
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self {
            outage: is_outage(&error),
            error: error.into(),
        }
    }
}

impl From<MaterialsError> for Failure {
    fn from(error: MaterialsError) -> Self {
        Error::AwsCryptographicMaterialProvidersError { error }.into()
    }
}

fn is_outage(error: &Error) -> bool {
    match error {
        Error::CollectionOfErrors { list, .. } => list.iter().any(is_outage),
        Error::AwsCryptographicMaterialProvidersError { error } => is_materials_outage(error),
        Error::Opaque { .. } | Error::OpaqueWithText { .. } => true,
        _ => false,
    }
}

fn is_materials_outage(error: &MaterialsError) -> bool {
    match error {
        MaterialsError::CollectionOfErrors { list, .. } => list.iter().any(is_materials_outage),
        MaterialsError::KeyStoreError { error } => is_key_store_outage(error),
        MaterialsError::DynamoDB_20120810Error { .. }
        | MaterialsError::TrentServiceError { .. }
        | MaterialsError::Opaque { .. }
        | MaterialsError::OpaqueWithText { .. } => true,
        _ => false,
    }
}

fn is_key_store_outage(error: &KeyStoreError) -> bool {
    match error {
        KeyStoreError::CollectionOfErrors { list, .. } => list.iter().any(is_key_store_outage),
        // The store answered: there is no such key, or its row is not valid.
        KeyStoreError::KeyStoreException { .. } | KeyStoreError::ValidationError(_) => false,
        _ => true,
    }
}
