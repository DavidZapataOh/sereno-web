//! What the bucket holds, and who can read it.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use aws_sdk_s3::{
    Client,
    config::{BehaviorVersion, Credentials, Region},
    operation::{
        delete_object::DeleteObjectOutput,
        get_object::{GetObjectError, GetObjectOutput},
        put_object::{PutObjectError, PutObjectOutput},
    },
    primitives::{ByteStream, SdkBody},
    types::error::NoSuchKey,
};
use aws_smithy_mocks::{MockResponse, RuleMode, mock, mock_client};
use aws_smithy_runtime_api::{client::orchestrator::HttpResponse, http::StatusCode};
use common::UserId;
use uuid::Uuid;
use vault::{Entity, Files, MAX_FILE_BYTES, Place, VaultError};

use crate::world::{World, somebody};

type Objects = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// S3 with one bucket, as far as `Files` uses it.
fn bucket() -> (Client, Objects) {
    let objects = Objects::default();
    let kept = Arc::clone(&objects);
    let put = mock!(Client::put_object)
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
    let kept = Arc::clone(&objects);
    let get = mock!(Client::get_object)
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
    let kept = Arc::clone(&objects);
    let delete = mock!(Client::delete_object)
        .match_requests(|request| request.bucket() == Some("documents"))
        .then_compute_output(move |request| {
            kept.lock()
                .expect("objects")
                .remove(request.key().unwrap_or_default());
            DeleteObjectOutput::builder().build()
        });
    let client = mock_client!(aws_sdk_s3, RuleMode::MatchAny, [&put, &get, &delete]);
    (client, objects)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_of_the_bucket_shows_no_text() {
    let world = World::start().await;
    let ana = somebody().user;
    world.admin().create(ana).await.expect("a key");
    let (s3, objects) = bucket();
    let files = Files::new(&s3, "documents".to_owned(), world.vault().await);
    let texts: Vec<_> = (0..1_000)
        .map(|n| format!("Arriendo canario {n:04}"))
        .collect();
    let mut saved = Vec::new();
    for page in texts.chunks(50) {
        let (id, file) = (Uuid::now_v7(), page.join("\n").into_bytes());
        files.put(ana, id, file.clone()).await.expect("saved");
        saved.push((id, file));
    }
    let copy = objects.lock().expect("objects").clone();
    assert_eq!(copy.len(), saved.len());
    for (key, body) in &copy {
        assert!(!key.contains(&ana.to_string()), "{key}");
        let found = body.windows(16).any(|part| part == b"Arriendo canario");
        assert!(!found, "{key}");
    }
    for (id, file) in saved {
        assert_eq!(*files.get(ana, id).await.expect("opened"), file);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_opens_only_as_its_own_document() {
    let world = World::start().await;
    let (ana, beto) = (somebody().user, somebody().user);
    for user in [ana, beto] {
        world.admin().create(user).await.expect("a key");
    }
    let (s3, objects) = bucket();
    let vault = world.vault().await;
    let files = Files::new(&s3, "documents".to_owned(), vault.clone());
    let (one, other) = (Uuid::now_v7(), Uuid::now_v7());
    files.put(ana, one, b"one".to_vec()).await.expect("saved");
    files
        .put(ana, other, b"other".to_vec())
        .await
        .expect("saved");
    assert!(matches!(
        files.get(beto, one).await,
        Err(VaultError::Rejected)
    ));

    let swapped = objects.lock().expect("objects")[&format!("documents/{other}")].clone();
    let row = Place {
        user: ana,
        entity: Entity::Document,
        row: other,
    };
    assert!(matches!(
        vault.open::<String>(&row, &swapped).await,
        Err(VaultError::Rejected)
    ));
    objects
        .lock()
        .expect("objects")
        .insert(format!("documents/{one}"), swapped);
    assert!(matches!(
        files.get(ana, one).await,
        Err(VaultError::Rejected)
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_file_is_missing_and_a_large_one_is_not_taken() {
    let world = World::start().await;
    let ana = somebody().user;
    world.admin().create(ana).await.expect("a key");
    let (s3, objects) = bucket();
    let files = Files::new(&s3, "documents".to_owned(), world.vault().await);
    let id = Uuid::now_v7();
    files
        .put(ana, id, vec![7; MAX_FILE_BYTES])
        .await
        .expect("saved");
    assert_eq!(
        files.get(ana, id).await.expect("opened").len(),
        MAX_FILE_BYTES
    );
    for _ in 0..2 {
        files.remove(id).await.expect("removed");
    }
    assert!(matches!(files.get(ana, id).await, Err(VaultError::Missing)));

    let large = files.put(ana, id, vec![7; MAX_FILE_BYTES + 1]).await;
    assert!(matches!(large, Err(VaultError::TooLarge)));
    assert!(objects.lock().expect("objects").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failure_of_the_bucket_is_told_as_one() {
    let world = World::start().await;
    let ana = somebody().user;
    world.admin().create(ana).await.expect("a key");
    let vault = world.vault().await;
    for status in [403, 503] {
        let answer = move || {
            let status = StatusCode::try_from(status).expect("a status");
            HttpResponse::new(status, SdkBody::empty())
        };
        let put = mock!(Client::put_object).then_http_response(answer);
        let get = mock!(Client::get_object).then_http_response(answer);
        let delete = mock!(Client::delete_object).then_http_response(answer);
        let s3 = mock_client!(aws_sdk_s3, RuleMode::MatchAny, [&put, &get, &delete]);
        let files = Files::new(&s3, "documents".to_owned(), vault.clone());
        assert_unavailable(&files, ana).await;
    }
}

#[tokio::test]
async fn a_bucket_that_never_answers_is_given_up() {
    let world = World::start().await;
    let ana = somebody().user;
    world.admin().create(ana).await.expect("a key");
    let silent = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let s3 = Client::from_conf(
        aws_sdk_s3::Config::builder()
            .behavior_version(BehaviorVersion::latest())
            .region(Region::from_static("us-east-1"))
            .credentials_provider(Credentials::for_tests())
            .force_path_style(true)
            .endpoint_url(format!(
                "http://{}",
                silent.local_addr().expect("its address")
            ))
            .build(),
    );
    let files = Files::new(&s3, "documents".to_owned(), world.vault().await);
    // Time jumps ahead whenever all that is left is to wait.
    tokio::time::pause();
    let given_up = tokio::time::timeout(Duration::from_secs(200), assert_unavailable(&files, ana));
    given_up.await.expect("each in a minute");
}

async fn assert_unavailable(files: &Files, user: UserId) {
    let id = Uuid::now_v7();
    let put = files.put(user, id, b"x".to_vec()).await;
    assert!(matches!(put, Err(VaultError::Unavailable(_))), "{put:?}");
    let get = files.get(user, id).await;
    assert!(matches!(get, Err(VaultError::Unavailable(_))), "{get:?}");
    let remove = files.remove(id).await;
    assert!(
        matches!(remove, Err(VaultError::Unavailable(_))),
        "{remove:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_too_large_to_be_ours_is_not_read() {
    let world = World::start().await;
    let get = mock!(Client::get_object).then_output(|| {
        GetObjectOutput::builder()
            .content_length(400 * 1024 * 1024)
            .body(ByteStream::from_static(b"never read"))
            .build()
    });
    let s3 = mock_client!(aws_sdk_s3, [&get]);
    let files = Files::new(&s3, "documents".to_owned(), world.vault().await);
    // Nobody has a key here: reading it would end in `NoKey`.
    let got = files.get(somebody().user, Uuid::now_v7()).await;
    assert!(matches!(got, Err(VaultError::Rejected)), "{got:?}");
}

/// Prints how long a statement of 5 MB takes, and the largest file.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement"]
async fn measure_files() {
    let world = World::start().await;
    let ana = somebody().user;
    world.admin().create(ana).await.expect("a key");
    let files = Files::new(&bucket().0, "documents".to_owned(), world.vault().await);
    for bytes in [5_000_000, MAX_FILE_BYTES] {
        let (mut saved, mut opened) = (Vec::new(), Vec::new());
        for _ in 0..20 {
            let (id, file) = (Uuid::now_v7(), vec![7; bytes]);
            let start = Instant::now();
            files.put(ana, id, file).await.expect("saved");
            saved.push(start.elapsed());
            let start = Instant::now();
            files.get(ana, id).await.expect("opened");
            opened.push(start.elapsed());
            files.remove(id).await.expect("removed");
        }
        saved.sort();
        opened.sort();
        println!(
            "{bytes}: put {:?} max {:?}, get {:?} max {:?}",
            saved[10], saved[19], opened[10], opened[19]
        );
    }
}
