use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use aws_sdk_dynamodb::{
    config::{
        BehaviorVersion, ConfigBag, Credentials, Intercept, Region, RuntimeComponents,
        interceptors::BeforeSerializationInterceptorContextRef,
    },
    operation::get_item::GetItemInput,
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
use aws_sdk_s3::{
    operation::{
        delete_object::DeleteObjectOutput,
        get_object::{GetObjectError, GetObjectOutput},
        list_objects_v2::ListObjectsV2Output,
        put_object::{PutObjectError, PutObjectOutput},
    },
    primitives::ByteStream,
    types::{Object, error::NoSuchKey},
};
use aws_smithy_mocks::{MockResponse, RuleMode, mock, mock_client};
use common::UserId;
use testcontainers::{
    ContainerAsync, GenericImage,
    core::{IntoContainerPort as _, WaitFor},
    runners::AsyncRunner as _,
};
use uuid::Uuid;
use vault::{BoxError, Entity, KeyAdmin, KeyStoreConfig, Place, Vault};

pub const KEY_ARN: &str =
    "arn:aws:kms:us-east-1:111111111111:key/mrk-0f1e2d3c4b5a69788796a5b4c3d2e1f0";
pub const KEPT_FOR: Duration = Duration::from_secs(2);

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
pub struct Kms {
    pub down: Arc<AtomicBool>,
    /// Takes two seconds for this person.
    pub slow_for: Arc<Mutex<Option<UserId>>>,
    pub decrypted: Arc<AtomicUsize>,
}

impl Kms {
    pub fn client(&self) -> aws_sdk_kms::Client {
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
        let Self {
            down,
            slow_for,
            decrypted,
        } = self.clone();
        let decrypt = mock!(aws_sdk_kms::Client::decrypt).then_compute_response(move |input| {
            decrypted.fetch_add(1, Ordering::SeqCst);
            let slow = slow_for
                .lock()
                .expect("a person")
                .map(|user| user.to_string());
            let asked = input
                .encryption_context()
                .and_then(|c| c.get("branch-key-id"));
            if slow.is_some() && slow.as_ref() == asked {
                thread::sleep(Duration::from_secs(2));
            }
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

pub type Objects = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// S3 with one bucket, as far as this crate uses it.
pub fn bucket(objects: &Objects) -> aws_sdk_s3::Client {
    let kept = Arc::clone(objects);
    let put = mock!(aws_sdk_s3::Client::put_object)
        .match_requests(|request| request.bucket() == Some("documents"))
        .then_compute_response(move |request| {
            let (Some(key), Some(body)) = (request.key(), request.body().bytes()) else {
                return MockResponse::Error(PutObjectError::unhandled("no key or body"));
            };
            kept.lock()
                .expect("objects")
                .insert(key.to_owned(), body.to_vec());
            MockResponse::Output(PutObjectOutput::builder().build())
        });
    let kept = Arc::clone(objects);
    let get = mock!(aws_sdk_s3::Client::get_object)
        .match_requests(|request| request.bucket() == Some("documents"))
        .then_compute_response(move |request| {
            match kept
                .lock()
                .expect("objects")
                .get(request.key().unwrap_or_default())
            {
                Some(body) => MockResponse::Output(
                    GetObjectOutput::builder()
                        .content_length(i64::try_from(body.len()).expect("a length"))
                        .body(ByteStream::from(body.clone()))
                        .build(),
                ),
                None => {
                    MockResponse::Error(GetObjectError::NoSuchKey(NoSuchKey::builder().build()))
                }
            }
        });
    let kept = Arc::clone(objects);
    let delete = mock!(aws_sdk_s3::Client::delete_object)
        .match_requests(|request| request.bucket() == Some("documents"))
        .then_compute_output(move |request| {
            kept.lock()
                .expect("objects")
                .remove(request.key().unwrap_or_default());
            DeleteObjectOutput::builder().build()
        });
    let kept = Arc::clone(objects);
    let list = mock!(aws_sdk_s3::Client::list_objects_v2)
        .match_requests(|request| request.bucket() == Some("documents"))
        .then_compute_output(move |request| {
            let prefix = request.prefix().unwrap_or_default();
            let kept = kept.lock().expect("objects");
            let found = kept.keys().filter(|key| key.starts_with(prefix));
            ListObjectsV2Output::builder()
                .set_contents(Some(
                    found
                        .map(|key| Object::builder().key(key).build())
                        .collect(),
                ))
                .build()
        });
    mock_client!(aws_sdk_s3, RuleMode::MatchAny, [&put, &get, &delete, &list])
}

/// `DynamoDB` local never gives an old row, so asking for one is an error here.
#[derive(Debug)]
struct NoOldRows;

impl Intercept for NoOldRows {
    fn name(&self) -> &'static str {
        "NoOldRows"
    }

    fn read_before_serialization(
        &self,
        context: &BeforeSerializationInterceptorContextRef<'_>,
        _: &RuntimeComponents,
        _: &mut ConfigBag,
    ) -> Result<(), BoxError> {
        match context.input().downcast_ref::<GetItemInput>() {
            Some(input) if input.consistent_read() != Some(true) => Err("an old row".into()),
            _ => Ok(()),
        }
    }
}

pub fn dynamodb(port: u16) -> aws_sdk_dynamodb::Client {
    aws_sdk_dynamodb::Client::from_conf(
        aws_sdk_dynamodb::Config::builder()
            .behavior_version(BehaviorVersion::latest())
            .region(Region::from_static("us-east-1"))
            .credentials_provider(Credentials::for_tests())
            .endpoint_url(format!("http://localhost:{port}"))
            .interceptor(NoOldRows)
            .build(),
    )
}

pub struct World {
    _container: ContainerAsync<GenericImage>,
    pub port: u16,
    pub dynamodb: aws_sdk_dynamodb::Client,
    pub kms: Kms,
    pub objects: Objects,
    pub config: KeyStoreConfig,
}

impl World {
    pub async fn start() -> Self {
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
        let dynamodb = dynamodb(port);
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
            port,
            dynamodb,
            kms: Kms::default(),
            objects: Objects::default(),
            config: KeyStoreConfig {
                table: "sereno-keystore".to_owned(),
                logical_name: "sereno-keystore".to_owned(),
                kms_key_arn: KEY_ARN.to_owned(),
                keys_kept: 100,
                kept_for: KEPT_FOR,
            },
        }
    }

    /// A process that has no key in memory yet.
    pub async fn vault(&self) -> Vault {
        Vault::new(&self.kms.client(), &self.dynamodb, &self.config)
            .await
            .expect("a vault")
    }

    pub fn admin(&self) -> KeyAdmin {
        self.admin_with(&bucket(&self.objects))
    }

    pub fn admin_with(&self, s3: &aws_sdk_s3::Client) -> KeyAdmin {
        let documents = "documents".to_owned();
        KeyAdmin::new(
            &self.kms.client(),
            &self.dynamodb,
            s3,
            documents,
            &self.config,
        )
        .expect("an admin")
    }

    pub async fn rows(&self) -> i32 {
        self.dynamodb
            .scan()
            .table_name("sereno-keystore")
            .send()
            .await
            .expect("scan")
            .count()
    }
}

pub fn somebody() -> Place {
    Place {
        user: UserId::new(Uuid::now_v7()),
        entity: Entity::Person,
        row: Uuid::now_v7(),
    }
}
