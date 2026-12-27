use std::collections::HashMap;

use aws_esdk::{
    client::Client,
    material_providers::{
        client::Client as MaterialProviders,
        types::{
            EsdkAlgorithmSuiteId,
            cryptographic_materials_manager::CryptographicMaterialsManagerRef, keyring::KeyringRef,
            material_providers_config::MaterialProvidersConfig,
        },
    },
    types::aws_encryption_sdk_config::AwsEncryptionSdkConfig,
};
use common::UserId;
use uuid::Uuid;

use crate::BoxError;

pub(crate) const USER: &str = "user";
const ENTITY: &str = "entity";
const ROW: &str = "row";

/// What kind of row a sealed value belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entity {
    Person,
    Business,
    Account,
    Contract,
    Document,
    Transaction,
    Purpose,
    Receivable,
    SourceReading,
}

impl Entity {
    // Written into every sealed value: a name can never change.
    const fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Business => "business",
            Self::Account => "account",
            Self::Contract => "contract",
            Self::Document => "document",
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

#[derive(Clone)]
pub(crate) struct Sealer {
    client: Client,
    materials: CryptographicMaterialsManagerRef,
}

impl Sealer {
    pub(crate) async fn new(
        providers: &MaterialProviders,
        keyring: KeyringRef,
    ) -> Result<Self, BoxError> {
        // Requires committing suites on both sides unless told otherwise.
        let config = AwsEncryptionSdkConfig::builder()
            .max_encrypted_data_keys(1)
            .build()?;
        let keyring_materials = providers
            .create_default_cryptographic_materials_manager()
            .keyring(keyring)
            .send()
            .await?;
        // The place is authenticated but not stored in the message.
        let materials = providers
            .create_required_encryption_context_cmm()
            .underlying_cmm(keyring_materials)
            .required_encryption_context_keys(vec![
                USER.to_owned(),
                ENTITY.to_owned(),
                ROW.to_owned(),
            ])
            .send()
            .await?;
        Ok(Self {
            client: Client::from_conf(config)?,
            materials,
        })
    }

    pub(crate) async fn seal(
        &self,
        place: &Place,
        plaintext: Vec<u8>,
    ) -> Result<Vec<u8>, BoxError> {
        let sealed = self
            .client
            .encrypt()
            .plaintext(plaintext)
            .materials_manager(self.materials.clone())
            .encryption_context(place.context())
            // Whoever writes also reads, so a signature would protect nothing.
            .algorithm_suite_id(EsdkAlgorithmSuiteId::AlgAes256GcmHkdfSha512CommitKey)
            .send()
            .await?;
        Ok(sealed.ciphertext.map(Into::into).unwrap_or_default())
    }

    pub(crate) async fn open(&self, place: &Place, sealed: &[u8]) -> Result<Vec<u8>, BoxError> {
        let opened = self
            .client
            .decrypt()
            .ciphertext(sealed)
            .materials_manager(self.materials.clone())
            .encryption_context(place.context())
            .send()
            .await?;
        Ok(opened.plaintext.map(Into::into).unwrap_or_default())
    }
}

pub(crate) fn material_providers() -> Result<MaterialProviders, BoxError> {
    Ok(MaterialProviders::from_conf(
        MaterialProvidersConfig::builder().build()?,
    )?)
}

#[cfg(test)]
mod tests {
    use aws_esdk::material_providers::types::AesWrappingAlg;
    use proptest::prelude::*;

    use super::*;

    async fn sealer(key: u8) -> Sealer {
        let providers = material_providers().unwrap();
        let keyring = providers
            .create_raw_aes_keyring()
            .key_namespace("test")
            .key_name("test")
            .wrapping_key(vec![key; 32])
            .wrapping_alg(AesWrappingAlg::AlgAes256GcmIv12Tag16)
            .send()
            .await
            .unwrap();
        Sealer::new(&providers, keyring).await.unwrap()
    }

    fn place() -> Place {
        Place {
            user: UserId::new(Uuid::now_v7()),
            entity: Entity::Transaction,
            row: Uuid::now_v7(),
        }
    }

    #[tokio::test]
    async fn a_value_opens_only_where_it_was_sealed() {
        let vault = sealer(1).await;
        let here = place();
        let sealed = vault.seal(&here, b"arriendo local".to_vec()).await.unwrap();
        assert_eq!(vault.open(&here, &sealed).await.unwrap(), b"arriendo local");
        let elsewhere = [
            Place {
                user: UserId::new(Uuid::now_v7()),
                ..here
            },
            Place {
                entity: Entity::Account,
                ..here
            },
            Place {
                row: Uuid::now_v7(),
                ..here
            },
        ];
        for place in elsewhere {
            assert!(vault.open(&place, &sealed).await.is_err(), "{place:?}");
        }
    }

    #[tokio::test]
    async fn another_key_does_not_open_it() {
        let here = place();
        let sealed = sealer(1).await.seal(&here, b"x".to_vec()).await.unwrap();
        assert!(sealer(2).await.open(&here, &sealed).await.is_err());
    }

    #[tokio::test]
    async fn a_change_in_any_byte_is_noticed() {
        let vault = sealer(1).await;
        let here = place();
        let sealed = vault.seal(&here, b"nomina".to_vec()).await.unwrap();
        for position in 0..sealed.len() {
            let mut altered = sealed.clone();
            altered[position] ^= 1;
            assert!(
                vault.open(&here, &altered).await.is_err(),
                "byte {position}"
            );
        }
        assert!(
            vault
                .open(&here, &sealed[..sealed.len() - 1])
                .await
                .is_err()
        );
        assert!(vault.open(&here, &[]).await.is_err());
    }

    #[tokio::test]
    async fn neither_the_value_nor_its_place_can_be_read() {
        let here = place();
        let sealed = sealer(1)
            .await
            .seal(&here, b"Maria Gomez".to_vec())
            .await
            .unwrap();
        let user = here.user.as_uuid().to_string();
        for secret in [b"Maria Gomez".as_slice(), user.as_bytes()] {
            assert!(!sealed.windows(secret.len()).any(|window| window == secret));
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn whatever_is_sealed_comes_back(value in prop::collection::vec(any::<u8>(), 0..9_000)) {
            let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
            let opened = runtime.block_on(async {
                let vault = sealer(1).await;
                let here = place();
                let sealed = vault.seal(&here, value.clone()).await.unwrap();
                vault.open(&here, &sealed).await.unwrap()
            });
            prop_assert_eq!(opened, value);
        }
    }
}
