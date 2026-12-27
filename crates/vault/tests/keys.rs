//! A person's key from its creation to its destruction, against `DynamoDB`
//! local and a KMS that, like the real one, only gives a key back with the
//! encryption context it was made with.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use aws_sdk_dynamodb::{
    config::{BehaviorVersion, Credentials, Region},
    types::{AttributeDefinition, BillingMode, KeySchemaElement, KeyType, ScalarAttributeType},
};
use aws_sdk_kms::{
    operation::{
        decrypt::{DecryptError, DecryptOutput},
        generate_data_key_without_plaintext::GenerateDataKeyWithoutPlaintextOutput,
        re_encrypt::ReEncryptOutput,
    },
    primitives::Blob,
    types::error::{InvalidCiphertextException, KmsInternalException},
};
use aws_smithy_mocks::{MockResponse, RuleMode, mock, mock_client};
use common::UserId;
use testcontainers::{
    ContainerAsync, GenericImage,
    core::{IntoContainerPort as _, WaitFor},
    runners::AsyncRunner as _,
};
use uuid::Uuid;
use vault::{Entity, KeyAdmin, KeyStoreConfig, Place, Vault, VaultError};

const KEY_ARN: &str = "arn:aws:kms:us-east-1:111111111111:key/0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0";
const KEPT_FOR: Duration = Duration::from_secs(2);

type Context = HashMap<String, String>;

fn wrap(key: &[u8], context: Option<&Context>) -> Blob {
    let context: BTreeMap<_, _> = context.into_iter().flatten().collect();
    Blob::new([key, format!("{context:?}").as_bytes()].concat())
}

fn unwrap(wrapped: Option<&Blob>, context: Option<&Context>) -> Option<Vec<u8>> {
    let key = wrapped?.as_ref().get(..32)?;
    (wrap(key, context) == *wrapped?).then(|| key.to_vec())
}

#[derive(Clone, Default)]
struct Kms {
    down: Arc<AtomicBool>,
    decrypted: Arc<AtomicUsize>,
}

impl Kms {
    fn client(&self) -> aws_sdk_kms::Client {
        let made = AtomicUsize::new(1);
        let generate = mock!(aws_sdk_kms::Client::generate_data_key_without_plaintext)
            .then_compute_output(move |input| {
                let mut key = [7; 32];
                key[..8].copy_from_slice(&made.fetch_add(1, Ordering::SeqCst).to_be_bytes());
                GenerateDataKeyWithoutPlaintextOutput::builder()
                    .key_id(KEY_ARN)
                    .ciphertext_blob(wrap(&key, input.encryption_context()))
                    .build()
            });
        let re_encrypt = mock!(aws_sdk_kms::Client::re_encrypt).then_compute_output(|input| {
            let key = unwrap(input.ciphertext_blob(), input.source_encryption_context())
                .expect("the context it was made with");
            ReEncryptOutput::builder()
                .source_key_id(KEY_ARN)
                .key_id(KEY_ARN)
                .ciphertext_blob(wrap(&key, input.destination_encryption_context()))
                .build()
        });
        let Self { down, decrypted } = self.clone();
        let decrypt = mock!(aws_sdk_kms::Client::decrypt).then_compute_response(move |input| {
            decrypted.fetch_add(1, Ordering::SeqCst);
            if down.load(Ordering::SeqCst) {
                let error = KmsInternalException::builder().build();
                return MockResponse::Error(DecryptError::KmsInternalException(error));
            }
            match unwrap(input.ciphertext_blob(), input.encryption_context()) {
                Some(key) => MockResponse::Output(
                    DecryptOutput::builder()
                        .key_id(KEY_ARN)
                        .plaintext(Blob::new(key))
                        .build(),
                ),
                None => MockResponse::Error(DecryptError::InvalidCiphertextException(
                    InvalidCiphertextException::builder().build(),
                )),
            }
        });
        mock_client!(
            aws_sdk_kms,
            RuleMode::MatchAny,
            [&generate, &re_encrypt, &decrypt]
        )
    }
}

struct World {
    _container: ContainerAsync<GenericImage>,
    dynamodb: aws_sdk_dynamodb::Client,
    kms: Kms,
    config: KeyStoreConfig,
}

impl World {
    async fn start() -> Self {
        let container = GenericImage::new(
            "amazon/dynamodb-local",
            "3.3.2@sha256:6ada631ec7aa5fc83446855eb17233e3dad184fec47477e8140c6c569cfe0c86",
        )
        .with_exposed_port(8000.tcp())
        .with_wait_for(WaitFor::message_on_stdout("CorsParams"))
        .start()
        .await
        .expect("start DynamoDB local");
        let port = container.get_host_port_ipv4(8000).await.expect("its port");
        let dynamodb = aws_sdk_dynamodb::Client::from_conf(
            aws_sdk_dynamodb::Config::builder()
                .behavior_version(BehaviorVersion::latest())
                .region(Region::from_static("us-east-1"))
                .credentials_provider(Credentials::for_tests())
                .endpoint_url(format!("http://127.0.0.1:{port}"))
                .build(),
        );
        // It says it is ready a little before it listens.
        for _ in 0..100 {
            if dynamodb.list_tables().send().await.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        // As infra/modules/keystore makes it.
        let mut table = dynamodb
            .create_table()
            .table_name("sereno-keystore")
            .billing_mode(BillingMode::PayPerRequest);
        for (name, kind) in [("branch-key-id", KeyType::Hash), ("type", KeyType::Range)] {
            let key = KeySchemaElement::builder()
                .attribute_name(name)
                .key_type(kind);
            let attribute = AttributeDefinition::builder()
                .attribute_name(name)
                .attribute_type(ScalarAttributeType::S);
            table = table
                .key_schema(key.build().expect("a key"))
                .attribute_definitions(attribute.build().expect("an attribute"));
        }
        table.send().await.expect("create the table");
        Self {
            _container: container,
            dynamodb,
            kms: Kms::default(),
            config: KeyStoreConfig {
                table: "sereno-keystore".to_owned(),
                logical_name: "sereno-keystore".to_owned(),
                kms_key_arn: KEY_ARN.to_owned(),
                people_kept: 100,
                kept_for: KEPT_FOR,
            },
        }
    }

    /// A process that has no key in memory yet.
    async fn vault(&self) -> Vault {
        Vault::new(self.kms.client(), self.dynamodb.clone(), &self.config)
            .await
            .expect("a vault")
    }

    fn admin(&self) -> KeyAdmin {
        KeyAdmin::new(self.kms.client(), self.dynamodb.clone(), &self.config).expect("an admin")
    }

    async fn rows(&self) -> i32 {
        self.dynamodb
            .scan()
            .table_name("sereno-keystore")
            .send()
            .await
            .expect("scan")
            .count()
    }
}

fn somebody() -> Place {
    Place {
        user: UserId::new(Uuid::now_v7()),
        entity: Entity::Person,
        row: Uuid::now_v7(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn renewing_a_key_loses_nothing() {
    let world = World::start().await;
    let (admin, ana) = (world.admin(), somebody());
    admin.create(ana.user).await.expect("a key");
    let mut sealed = Vec::new();
    for round in 0..4 {
        let written = format!("round {round}");
        let value = world
            .vault()
            .await
            .seal(&ana, &written)
            .await
            .expect("sealed");
        sealed.push((written, value));
        admin.renew(ana.user).await.expect("renewed");
    }
    let vault = world.vault().await;
    for (written, value) in &sealed {
        assert_eq!(
            vault.open::<String>(&ana, value).await.expect("opened"),
            *written
        );
    }
    // The active one, five versions and the one for searches.
    assert_eq!(world.rows().await, 7);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_destroyed_key_opens_nothing_and_leaves_others_alone() {
    let world = World::start().await;
    let (admin, ana, luis) = (world.admin(), somebody(), somebody());
    for user in [ana.user, luis.user] {
        admin.create(user).await.expect("a key");
    }
    let running = world.vault().await;
    let hers = running.seal(&ana, &"arriendo").await.expect("sealed");
    let his = running.seal(&luis, &"nomina").await.expect("sealed");
    admin.renew(ana.user).await.expect("renewed");
    let opened = running.open::<String>(&ana, &hers).await;
    assert_eq!(opened.expect("still hers"), "arriendo");

    assert_eq!(admin.destroy(ana.user).await.expect("destroyed"), 4);
    assert_eq!(admin.destroy(ana.user).await.expect("again"), 0);
    let new = world.vault().await;
    assert!(matches!(
        new.open::<String>(&ana, &hers).await,
        Err(VaultError::NoKey)
    ));
    assert!(matches!(new.seal(&ana, &"x").await, Err(VaultError::NoKey)));
    assert!(matches!(
        admin.renew(ana.user).await,
        Err(VaultError::NoKey)
    ));
    tokio::time::sleep(KEPT_FOR + Duration::from_secs(1)).await;
    let opened = running.open::<String>(&ana, &hers).await;
    assert!(matches!(opened, Err(VaultError::NoKey)), "{opened:?}");
    let sealed = running.seal(&ana, &"x").await;
    assert!(matches!(sealed, Err(VaultError::NoKey)), "{sealed:?}");

    assert_eq!(
        running.open::<String>(&luis, &his).await.expect("his"),
        "nomina"
    );
    assert_eq!(world.rows().await, 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_key_does_not_open_what_the_destroyed_one_sealed() {
    let world = World::start().await;
    let (admin, ana) = (world.admin(), somebody());
    admin.create(ana.user).await.expect("a key");
    let sealed = world.vault().await.seal(&ana, &"x").await.expect("sealed");
    admin.destroy(ana.user).await.expect("destroyed");
    admin.create(ana.user).await.expect("another key");
    let opened = world.vault().await.open::<String>(&ana, &sealed).await;
    assert!(matches!(opened, Err(VaultError::Rejected)), "{opened:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn creating_a_key_twice_keeps_the_first() {
    let world = World::start().await;
    let (admin, ana) = (world.admin(), somebody());
    admin.create(ana.user).await.expect("a key");
    let sealed = world.vault().await.seal(&ana, &"x").await.expect("sealed");
    admin.create(ana.user).await.expect("the same key");
    assert_eq!(
        world
            .vault()
            .await
            .open::<String>(&ana, &sealed)
            .await
            .expect("opened"),
        "x"
    );
    assert_eq!(world.rows().await, 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_outage_is_not_told_as_tampering() {
    let world = World::start().await;
    let (admin, ana) = (world.admin(), somebody());
    admin.create(ana.user).await.expect("a key");
    let mut sealed = world.vault().await.seal(&ana, &"x").await.expect("sealed");
    let vault = world.vault().await;
    world.kms.down.store(true, Ordering::SeqCst);
    assert!(matches!(
        vault.open::<String>(&ana, &sealed).await,
        Err(VaultError::Unavailable(_))
    ));
    assert!(matches!(
        vault.seal(&ana, &"x").await,
        Err(VaultError::Unavailable(_))
    ));
    world.kms.down.store(false, Ordering::SeqCst);
    assert_eq!(
        vault.open::<String>(&ana, &sealed).await.expect("opened"),
        "x"
    );
    assert!(matches!(
        vault.open::<u8>(&ana, &sealed).await,
        Err(VaultError::Decode)
    ));
    *sealed.last_mut().expect("a byte") ^= 1;
    assert!(matches!(
        vault.open::<String>(&ana, &sealed).await,
        Err(VaultError::Rejected)
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn kms_is_asked_once_while_the_key_is_in_memory() {
    let mut world = World::start().await;
    world.config.kept_for = Duration::from_secs(300);
    let ana = somebody();
    world.admin().create(ana.user).await.expect("a key");
    let vault = world.vault().await;
    let sealed = vault.seal(&ana, &"x").await.expect("sealed");
    vault.open::<String>(&ana, &sealed).await.expect("opened");
    let asked = world.kms.decrypted.load(Ordering::SeqCst);
    for _ in 0..50 {
        let sealed = vault.seal(&ana, &"x").await.expect("sealed");
        vault.open::<String>(&ana, &sealed).await.expect("opened");
    }
    assert_eq!(world.kms.decrypted.load(Ordering::SeqCst), asked);
}
