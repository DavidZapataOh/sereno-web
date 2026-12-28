//! A person's key from its creation to its destruction, against `DynamoDB`
//! local and a KMS that, like the real one, only gives a key back with the
//! encryption context it was made with.

mod aws;
mod database;
mod files;
mod world;

use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use aws_sdk_dynamodb::config::{BehaviorVersion, Credentials, Region};
use aws_sdk_s3::{
    operation::{
        list_objects_v2::{ListObjectsV2Error, ListObjectsV2Output},
        put_object::PutObjectError,
    },
    types::Object,
};
use aws_smithy_mocks::{MockResponse, RuleMode, mock, mock_client};
use common::{Currency, Money, UserId};
use fiscal::{FilingFacts, PublicKey, Question, packages};
use time::OffsetDateTime;
use vault::{DocumentKey, DocumentKind, Entity, Place, Vault, VaultError};

use crate::world::{KEPT_FOR, KEY_ARN, World, dynamodb, somebody};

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
async fn whoever_lost_their_key_never_gets_another() {
    let world = World::start().await;
    let (admin, ana, luis) = (world.admin(), somebody(), somebody());
    admin.create(ana.user).await.expect("a key");
    admin.destroy(ana.user).await.expect("destroyed");
    let again = admin.create(ana.user).await;
    assert!(matches!(again, Err(VaultError::Destroyed)), "{again:?}");
    assert_eq!(world.rows().await, 0);
    let listed: Vec<_> = world
        .objects
        .lock()
        .expect("objects")
        .keys()
        .cloned()
        .collect();
    assert_eq!(listed, [format!("destroyed-keys/{}", ana.user)]);
    admin.create(luis.user).await.expect("others get theirs");
}

/// The list says who to destroy again when the store comes back from a copy,
/// so nobody may be destroyed without being on it.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_is_not_destroyed_before_it_is_on_the_list() {
    let world = World::start().await;
    let ana = somebody();
    world.admin().create(ana.user).await.expect("a key");
    let down = mock!(aws_sdk_s3::Client::put_object)
        .then_error(|| PutObjectError::unhandled("S3 is down"));
    let s3 = mock_client!(aws_sdk_s3, RuleMode::MatchAny, [&down]);
    let destroyed = world.admin_with(&s3).destroy(ana.user).await;
    assert!(
        matches!(destroyed, Err(VaultError::Unavailable(_))),
        "{destroyed:?}"
    );
    assert_eq!(world.rows().await, 3);
}

/// S3 whose list answers in turn: `None` fails, and the last answer repeats.
fn listing(answers: &'static [Option<bool>], user: UserId) -> aws_sdk_s3::Client {
    let asked = AtomicUsize::new(0);
    let list = mock!(aws_sdk_s3::Client::list_objects_v2).then_compute_response(move |_| {
        let turn = asked.fetch_add(1, Ordering::SeqCst).min(answers.len() - 1);
        let Some(listed) = answers[turn] else {
            return MockResponse::Error(ListObjectsV2Error::unhandled("S3 is down"));
        };
        let object = Object::builder().key(format!("destroyed-keys/{user}"));
        MockResponse::Output(
            ListObjectsV2Output::builder()
                .set_contents(listed.then(|| vec![object.build()]))
                .build(),
        )
    });
    mock_client!(aws_sdk_s3, RuleMode::MatchAny, [&list])
}

/// Destroyed after the list was read and before the key was made.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_made_while_it_was_being_destroyed_does_not_stay() {
    let world = World::start().await;
    let ana = somebody().user;
    let admin = world.admin_with(&listing(&[Some(false), Some(true)], ana));
    let made = admin.create(ana).await;
    assert!(matches!(made, Err(VaultError::Destroyed)), "{made:?}");
    assert_eq!(world.rows().await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_creation_cut_short_leaves_no_key_once_tried_again() {
    let world = World::start().await;
    let ana = somebody().user;
    let admin = world.admin_with(&listing(&[Some(false), None, Some(true)], ana));
    let made = admin.create(ana).await;
    assert!(matches!(made, Err(VaultError::Unavailable(_))), "{made:?}");
    assert_eq!(world.rows().await, 3);
    let again = admin.create(ana).await;
    assert!(matches!(again, Err(VaultError::Destroyed)), "{again:?}");
    assert_eq!(world.rows().await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_gets_a_key_while_the_list_cannot_be_read() {
    let world = World::start().await;
    let ana = somebody().user;
    let made = world.admin_with(&listing(&[None], ana)).create(ana).await;
    assert!(matches!(made, Err(VaultError::Unavailable(_))), "{made:?}");
    assert_eq!(world.rows().await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_document_is_known_again_by_every_process() {
    let world = World::start().await;
    let admin = world.admin();
    let missing = world.vault().await.document_key().await.map(drop);
    assert!(matches!(missing, Err(VaultError::NoKey)), "{missing:?}");

    admin.create_document_key().await.expect("made");
    let cc = |key: DocumentKey| key.fingerprint(DocumentKind::Cc, "1.020.304.050");
    let first = cc(world.vault().await.document_key().await.expect("the key"));
    assert!(first.is_some());
    admin.create_document_key().await.expect("the same one");
    let mut elsewhere = world.config.clone();
    elsewhere.kms_key_arn = KEY_ARN.replace("us-east-1", "us-east-2");
    let elsewhere = Vault::new(&world.kms.client(), &world.dynamodb, &elsewhere).await;
    for vault in [world.vault().await, elsewhere.expect("a vault")] {
        assert_eq!(cc(vault.document_key().await.expect("the key")), first);
    }
    assert_eq!(world.rows().await, 3);

    world.kms.down.store(true, Ordering::SeqCst);
    let down = world.vault().await.document_key().await.map(drop);
    assert!(matches!(down, Err(VaultError::Unavailable(_))), "{down:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_receipt_is_checked_with_the_key_that_signed_it() {
    let world = World::start().await;
    let admin = world.admin();
    let missing = world.vault().await.receipt_signer(1).await.map(drop);
    assert!(matches!(missing, Err(VaultError::NoKey)), "{missing:?}");

    let nothing = Money::new(0, Currency::COP);
    let question = Question::Filing(FilingFacts {
        equity: nothing,
        income: nothing,
        card_spending: nothing,
        purchases: nothing,
        deposits: nothing,
        vat_responsible: false,
        simple_regime: false,
    });
    let now = OffsetDateTime::now_utc();
    let (mut keys, mut receipts) = (Vec::new(), Vec::new());
    for version in [1, 2] {
        admin.create_receipt_key(version).await.expect("made");
        let signer = world.vault().await.receipt_signer(version).await;
        let signer = signer.expect("a signer");
        let receipt = packages()[0].receipt(&question).expect("a receipt");
        receipts.push(receipt.sign(now, signer.id(), |message| signer.sign(message)));
        keys.push(PublicKey {
            id: signer.id().to_owned(),
            bytes: signer.public_key(),
        });
    }
    assert_ne!(keys[0].bytes, keys[1].bytes);
    for receipt in &receipts {
        let (receipt, issued_at) = receipt.verify(&keys).expect("ours");
        assert_eq!((receipt.replay(&question), issued_at), (Ok(()), now));
    }

    admin.create_receipt_key(1).await.expect("the same one");
    let again = world.vault().await.receipt_signer(1).await;
    assert_eq!(again.expect("a signer").public_key(), keys[0].bytes);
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

#[tokio::test(flavor = "multi_thread")]
async fn a_value_opens_only_where_it_was_sealed() {
    let world = World::start().await;
    let (admin, ana, luis) = (world.admin(), somebody(), somebody());
    for user in [ana.user, luis.user] {
        admin.create(user).await.expect("a key");
    }
    let vault = world.vault().await;
    let sealed = vault.seal(&ana, &"arriendo").await.expect("sealed");
    let elsewhere = [
        Place {
            user: luis.user,
            ..ana
        },
        Place {
            entity: Entity::Account,
            ..ana
        },
        Place {
            row: luis.row,
            ..ana
        },
    ];
    for place in elsewhere {
        let opened = vault.open::<String>(&place, &sealed).await;
        assert!(matches!(opened, Err(VaultError::Rejected)), "{opened:?}");
    }
    let opened = vault.open::<String>(&ana, &sealed).await;
    assert_eq!(opened.expect("opened"), "arriendo");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_in_any_byte_is_noticed() {
    let world = World::start().await;
    let ana = somebody();
    world.admin().create(ana.user).await.expect("a key");
    let vault = world.vault().await;
    let sealed = vault.seal(&ana, &"nomina").await.expect("sealed");
    let altered = (0..sealed.len()).map(|position| {
        let mut altered = sealed.clone();
        altered[position] ^= 1;
        altered
    });
    let cut = [Vec::new(), sealed[..sealed.len() - 1].to_vec()];
    for (number, altered) in altered.chain(cut).enumerate() {
        let opened = vault.open::<String>(&ana, &altered).await;
        assert!(
            matches!(opened, Err(VaultError::Rejected)),
            "{number}: {opened:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sealed_value_shows_only_whose_it_is() {
    let world = World::start().await;
    let ana = Place {
        entity: Entity::SourceReading,
        ..somebody()
    };
    world.admin().create(ana.user).await.expect("a key");
    let vault = world.vault().await;
    let sealed = vault.seal(&ana, &"Maria Gomez").await.expect("sealed");
    let shows = |text: &str| {
        sealed
            .windows(text.len())
            .any(|part| part == text.as_bytes())
    };
    assert!(!shows("Maria Gomez") && !shows("source_reading") && !shows(&ana.row.to_string()));
    assert!(shows(&ana.user.to_string()));
    // Message format 2, AES-256-GCM with key commitment and no signature:
    // https://docs.aws.amazon.com/encryption-sdk/latest/developer-guide/algorithms-reference.html
    assert_eq!(sealed[..3], [0x02, 0x04, 0x78]);
}

#[tokio::test(flavor = "multi_thread")]
async fn values_of_any_size_come_back() {
    // Around frames of 1 MiB; CBOR adds five bytes to a text this long.
    const FRAME: usize = 1024 * 1024;
    let world = World::start().await;
    let ana = somebody();
    world.admin().create(ana.user).await.expect("a key");
    let vault = world.vault().await;
    for size in [0, 1, FRAME - 6, FRAME - 5, FRAME - 4, 2 * FRAME - 5] {
        let value: String = ('a'..='z').cycle().take(size).collect();
        let sealed = vault.seal(&ana, &value).await.expect("sealed");
        assert_eq!(
            vault.open::<String>(&ana, &sealed).await.expect("opened"),
            value
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_made_up_message_is_rejected() {
    let world = World::start().await;
    let ana = somebody();
    world.admin().create(ana.user).await.expect("a key");
    let vault = world.vault().await;
    let sealed = vault.seal(&ana, &"x").await.expect("sealed");
    // As many stored context pairs as fit, each a call deeper in the library.
    let pairs: u16 = 10_000;
    let mut context = pairs.to_be_bytes().to_vec();
    for pair in 0..pairs {
        context.extend([0, 2]);
        // Different from each other, in order and in ASCII.
        context.extend([pair >> 7, pair & 0x7f].map(|part| part.to_be_bytes()[1]));
        context.extend([0, 0]);
    }
    let length = u16::try_from(context.len()).expect("it fits");
    let made_up = [
        &sealed[..35],
        &length.to_be_bytes(),
        &context,
        &sealed[37..],
    ]
    .concat();
    for message in [&made_up[..], &sealed[..36], &[]] {
        let opened = vault.open::<String>(&ana, message).await;
        assert!(matches!(opened, Err(VaultError::Rejected)), "{opened:?}");
    }
}

/// Opens everything at once in a process with two threads, as the server has, and
/// 80 for blocking calls,
/// and gives up after ten seconds.
fn opened_at_once(world: &World, sealed: Vec<(Place, Vec<u8>)>) -> usize {
    let (kms, port, config) = (world.kms.clone(), world.port, world.config.clone());
    let count = sealed.len();
    let (tell, told) = mpsc::channel();
    thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(80)
            .enable_all()
            .build()
            .expect("a runtime");
        runtime.block_on(async move {
            let vault = Vault::new(&kms.client(), &dynamodb(port), &config)
                .await
                .expect("a vault");
            for (place, sealed) in sealed {
                let (vault, tell) = (vault.clone(), tell.clone());
                tokio::spawn(async move {
                    let _ = tell.send(vault.open::<String>(&place, &sealed).await.is_ok());
                });
            }
            std::future::pending::<()>().await;
        });
    });
    let until = Instant::now() + Duration::from_secs(10);
    (0..count)
        .map_while(|_| {
            told.recv_timeout(until.saturating_duration_since(Instant::now()))
                .ok()
        })
        .filter(|opened| *opened)
        .count()
}

#[tokio::test(flavor = "multi_thread")]
async fn many_keys_are_fetched_at_once() {
    let world = World::start().await;
    let (admin, vault) = (world.admin(), world.vault().await);
    let mut sealed = Vec::new();
    for _ in 0..60 {
        let place = somebody();
        admin.create(place.user).await.expect("a key");
        sealed.push((place, vault.seal(&place, &"x").await.expect("sealed")));
    }
    // Many more than the threads there are for blocking calls.
    let same = vec![sealed[0].clone(); 600];
    assert_eq!(opened_at_once(&world, sealed), 60);
    assert_eq!(opened_at_once(&world, same), 600);
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_waits_for_the_key_of_somebody_else() {
    let mut world = World::start().await;
    world.config.kept_for = Duration::from_secs(300);
    let (admin, ana, luis) = (world.admin(), somebody(), somebody());
    for user in [ana.user, luis.user] {
        admin.create(user).await.expect("a key");
    }
    let vault = world.vault().await;
    vault.seal(&luis, &"x").await.expect("sealed");
    *world.kms.slow_for.lock().expect("a person") = Some(ana.user);
    let slow = tokio::spawn({
        let vault = vault.clone();
        async move { vault.seal(&ana, &"x").await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    vault.seal(&luis, &"x").await.expect("sealed");
    assert!(!slow.is_finished(), "waited for the other key");
    slow.await.expect("ran").expect("sealed");
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_asks_can_stop_waiting() {
    let world = World::start().await;
    let ana = somebody();
    world.admin().create(ana.user).await.expect("a key");
    let vault = world.vault().await;
    *world.kms.slow_for.lock().expect("a person") = Some(ana.user);
    let since = Instant::now();
    let sealed = tokio::time::timeout(Duration::from_millis(300), vault.seal(&ana, &"x")).await;
    assert!(sealed.is_err());
    assert!(
        since.elapsed() < Duration::from_secs(1),
        "{:?}",
        since.elapsed()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn people_without_a_key_do_not_delay_others() {
    let world = World::start().await;
    let luis = somebody();
    world.admin().create(luis.user).await.expect("a key");
    let vault = world.vault().await;
    let since = Instant::now();
    for _ in 0..25 {
        let sealed = vault.seal(&somebody(), &"x").await;
        assert!(matches!(sealed, Err(VaultError::NoKey)), "{sealed:?}");
    }
    vault.seal(&luis, &"x").await.expect("sealed");
    assert!(
        since.elapsed() < Duration::from_secs(5),
        "{:?}",
        since.elapsed()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_replica_of_the_kms_key_opens_what_the_first_sealed() {
    let mut world = World::start().await;
    let ana = somebody();
    world.admin().create(ana.user).await.expect("a key");
    let sealed = world.vault().await.seal(&ana, &"x").await.expect("sealed");
    world.config.kms_key_arn = KEY_ARN.replace("us-east-1", "us-east-2");
    let opened = world.vault().await.open::<String>(&ana, &sealed).await;
    assert_eq!(opened.expect("opened"), "x");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_is_kept_for_a_second_at_least() {
    let mut world = World::start().await;
    world.config.kept_for = Duration::from_millis(999);
    assert!(
        Vault::new(&world.kms.client(), &world.dynamodb, &world.config)
            .await
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_kms_key_is_not_told_as_tampering() {
    let mut world = World::start().await;
    let ana = somebody();
    world.admin().create(ana.user).await.expect("a key");
    let sealed = world.vault().await.seal(&ana, &"x").await.expect("sealed");
    world.config.kms_key_arn = KEY_ARN.replace("mrk-0f", "mrk-1f");
    let opened = world.vault().await.open::<String>(&ana, &sealed).await;
    assert!(
        matches!(opened, Err(VaultError::Unavailable(_))),
        "{opened:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kms_that_never_answers_is_given_up() {
    let world = World::start().await;
    let ana = somebody();
    world.admin().create(ana.user).await.expect("a key");
    let silent = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let kms = aws_sdk_kms::Client::from_conf(
        aws_sdk_kms::Config::builder()
            .behavior_version(BehaviorVersion::latest())
            .region(Region::from_static("us-east-1"))
            .credentials_provider(Credentials::for_tests())
            .endpoint_url(format!(
                "http://{}",
                silent.local_addr().expect("its address")
            ))
            .build(),
    );
    let vault = Vault::new(&kms, &world.dynamodb, &world.config)
        .await
        .expect("a vault");
    let sealed = tokio::time::timeout(Duration::from_secs(12), vault.seal(&ana, &"x")).await;
    assert!(
        matches!(sealed, Ok(Err(VaultError::Unavailable(_)))),
        "{sealed:?}"
    );
}
