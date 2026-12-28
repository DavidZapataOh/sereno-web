//! The whole life of a key in AWS itself. `scripts/vault/aws-drill.sh` makes
//! what it needs, runs it and takes everything away.

use std::{
    env,
    time::{Duration, Instant},
};

use aws_config::{BehaviorVersion, Region, SdkConfig};
use aws_credential_types::Credentials;
use aws_sdk_dynamodb::{error::ProvideErrorMetadata as _, types::AttributeValue};
use tokio::task::JoinSet;
use uuid::Uuid;
use vault::{
    DocumentKey, DocumentKind, Files, KeyAdmin, KeyStoreConfig, MAX_FILE_BYTES, Vault, VaultError,
};

use crate::world::somebody;

fn var(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("{name} is not set: run scripts/vault/aws-drill.sh"))
}

/// Signed in as the server or as who makes keys.
async fn signed_in(who: &str, region: &str) -> SdkConfig {
    let credentials = Credentials::new(
        var(&format!("{who}_ACCESS_KEY_ID")),
        var(&format!("{who}_SECRET_ACCESS_KEY")),
        Some(var(&format!("{who}_SESSION_TOKEN"))),
        None,
        "drill",
    );
    aws_config::defaults(BehaviorVersion::latest())
        .region(Region::new(region.to_owned()))
        .credentials_provider(credentials)
        .load()
        .await
}

fn config(kms_key_arn: String) -> KeyStoreConfig {
    KeyStoreConfig {
        table: var("DRILL_TABLE"),
        logical_name: var("DRILL_TABLE"),
        kms_key_arn,
        keys_kept: 1_000,
        kept_for: Duration::from_secs(5),
    }
}

async fn vault(aws: &SdkConfig, config: &KeyStoreConfig) -> Vault {
    let (kms, dynamodb) = (
        aws_sdk_kms::Client::new(aws),
        aws_sdk_dynamodb::Client::new(aws),
    );
    Vault::new(&kms, &dynamodb, config).await.expect("a vault")
}

fn admin(aws: &SdkConfig, config: &KeyStoreConfig) -> KeyAdmin {
    let (kms, dynamodb) = (
        aws_sdk_kms::Client::new(aws),
        aws_sdk_dynamodb::Client::new(aws),
    );
    let s3 = aws_sdk_s3::Client::new(aws);
    KeyAdmin::new(&kms, &dynamodb, &s3, var("DRILL_BUCKET"), config).expect("an administrator")
}

fn report(what: &str, mut took: Vec<Duration>) {
    took.sort();
    let at = |percent: usize| took[(took.len() * percent / 100).min(took.len() - 1)];
    println!(
        "{what}: p50 {:?}, p99 {:?}, n {}",
        at(50),
        at(99),
        took.len()
    );
}

#[tokio::test(flavor = "multi_thread")]
#[allow(clippy::too_many_lines)] // One life, told in order.
#[ignore = "needs AWS: run scripts/vault/aws-drill.sh"]
async fn a_key_lives_and_dies_in_aws() {
    let here = config(var("DRILL_KEY_ARN"));
    let server = signed_in("SERVER", "us-east-1").await;
    let keys = admin(&signed_in("ADMIN", "us-east-1").await, &here);
    let ana = somebody();

    // The server reads keys and nothing else.
    let as_server = admin(&server, &here);
    assert!(matches!(
        as_server.create(ana.user).await,
        Err(VaultError::Unavailable(_))
    ));
    keys.create(ana.user).await.expect("a key");
    assert!(matches!(
        as_server.renew(ana.user).await,
        Err(VaultError::Unavailable(_))
    ));
    assert!(matches!(
        as_server.destroy(ana.user).await,
        Err(VaultError::Unavailable(_))
    ));
    // It stops at the list, so the table is asked on its own.
    let refused = aws_sdk_dynamodb::Client::new(&server)
        .delete_item()
        .table_name(var("DRILL_TABLE"))
        .key("branch-key-id", AttributeValue::S(ana.user.to_string()))
        .key("type", AttributeValue::S("branch:ACTIVE".to_owned()))
        .send()
        .await
        .expect_err("the server deletes keys");
    assert_eq!(refused.code(), Some("AccessDeniedException"));
    let nobody = vault(&server, &here).await.seal(&somebody(), &"x").await;
    assert!(matches!(nobody, Err(VaultError::NoKey)), "{nobody:?}");

    keys.create_document_key().await.expect("made");
    let read = vault(&server, &here).await.document_key().await;
    let cc = |key: DocumentKey| key.fingerprint(DocumentKind::Cc, "1020304050");
    let document = cc(read.expect("the server reads it"));
    keys.create_receipt_key(1).await.expect("made");
    let signer = vault(&server, &here).await.receipt_signer(1).await;
    let public_key = signer.expect("the server reads it").public_key();

    // What was sealed before three renewals still opens.
    let mut sealed = Vec::new();
    for version in 0..4 {
        if version > 0 {
            keys.renew(ana.user).await.expect("renewed");
        }
        let fresh = vault(&server, &here).await;
        sealed.push(fresh.seal(&ana, &version).await.expect("sealed"));
    }
    // And in the other region, with the copy of the KMS key.
    let there = config(var("DRILL_REPLICA_ARN"));
    let elsewhere = signed_in("SERVER", "us-east-2").await;
    let kms = aws_sdk_kms::Client::new(&elsewhere);
    let dynamodb = aws_sdk_dynamodb::Client::new(&server);
    let recovered = Vault::new(&kms, &dynamodb, &there);
    for vault in [
        vault(&server, &here).await,
        recovered.await.expect("a vault"),
    ] {
        assert_eq!(cc(vault.document_key().await.expect("the key")), document);
        let signer = vault.receipt_signer(1).await.expect("the key");
        assert_eq!(signer.public_key(), public_key);
        for (version, sealed) in sealed.iter().enumerate() {
            assert_eq!(
                vault.open::<usize>(&ana, sealed).await.expect("opened"),
                version
            );
        }
    }

    // Many people at once, none of them known yet.
    let people: Vec<_> = (0..60).map(|_| somebody()).collect();
    let mut making = JoinSet::new();
    for person in people.clone() {
        let keys = keys.clone();
        making.spawn(async move { keys.create(person.user).await.expect("a key") });
    }
    making.join_all().await;
    let crowd = vault(&server, &here).await;
    let (start, mut sealing) = (Instant::now(), JoinSet::new());
    for person in people.clone() {
        let crowd = crowd.clone();
        sealing.spawn(async move {
            let start = Instant::now();
            crowd.seal(&person, &"x").await.expect("sealed");
            start.elapsed()
        });
    }
    report("60 people at once", sealing.join_all().await);
    println!("all 60: {:?}", start.elapsed());

    let (mut cold, mut warm) = (Vec::new(), Vec::new());
    let vault = vault(&server, &here).await;
    for person in &people {
        for took in [&mut cold, &mut warm] {
            let start = Instant::now();
            vault.seal(person, &"x").await.expect("sealed");
            took.push(start.elapsed());
        }
    }
    report("cold", cold);
    report("warm", warm);

    let files = Files::new(
        &aws_sdk_s3::Client::new(&server),
        var("DRILL_BUCKET"),
        vault.clone(),
    );
    let id = Uuid::now_v7();
    assert!(matches!(
        files.get(ana.user, id).await,
        Err(VaultError::Missing)
    ));
    for bytes in [5_000_000, MAX_FILE_BYTES] {
        let file: Vec<u8> = (0_u8..251).cycle().take(bytes).collect();
        let start = Instant::now();
        files.put(ana.user, id, file.clone()).await.expect("saved");
        let saved = start.elapsed();
        let read = files.get(ana.user, id).await.expect("read");
        assert!(read.as_slice().eq(&file), "another file came back");
        println!("{bytes} bytes: put {saved:?}, both {:?}", start.elapsed());
    }
    files.remove(id).await.expect("removed");
    assert!(matches!(
        files.get(ana.user, id).await,
        Err(VaultError::Missing)
    ));

    // Destroyed: at once for whoever starts, and soon for whoever had it.
    vault.open::<usize>(&ana, &sealed[3]).await.expect("opened");
    assert_eq!(keys.destroy(ana.user).await.expect("destroyed"), 6);
    let again = keys.create(ana.user).await;
    assert!(matches!(again, Err(VaultError::Destroyed)), "{again:?}");
    let restarted = self::vault(&server, &here).await;
    for sealed in &sealed {
        let opened = restarted.open::<usize>(&ana, sealed).await;
        assert!(matches!(opened, Err(VaultError::NoKey)), "{opened:?}");
    }
    tokio::time::sleep(Duration::from_secs(7)).await;
    let opened = vault.open::<usize>(&ana, &sealed[3]).await;
    assert!(matches!(opened, Err(VaultError::NoKey)), "{opened:?}");
}
