//! What a person's rows show to whoever takes a copy of the database.

use common::{Currency, UserId};
use ledger::{
    AccountSubtype, DocumentId, Source, SourceKey, TransactionDraft, TransactionId, TransactionKind,
};
use store::{NewAccount, Store};
use testcontainers::core::ExecCommand;
use time::macros::date;
use uuid::Uuid;
use vault::{Entity, Place};

use crate::world::{World, somebody};

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_of_the_database_shows_no_text() {
    let (world, (container, pool)) = tokio::join!(World::start(), store::testing::database(2));
    let (store, vault) = (Store::new(pool), world.vault().await);
    let user = UserId::new(Uuid::now_v7());
    world.admin().create(user).await.expect("a key");
    let key = vault.make_fingerprint_key(user).await.expect("their key");
    let opened = vault
        .open_fingerprint_key(user, &key)
        .await
        .expect("opened");

    let mut work = store.unit_of_work(user).await.expect("begin");
    work.create_person(&key).await.expect("person");
    let mut accounts = Vec::new();
    for subtype in [AccountSubtype::BankDeposit, AccountSubtype::Unclassified] {
        let account = NewAccount {
            subtype,
            currency: Currency::COP,
            business_id: None,
            institution: None,
            opened_on: date!(2026 - 01 - 01),
        };
        accounts.push(work.open_account(account).await.expect("account"));
    }
    let texts: Vec<_> = (0..1_000)
        .map(|n| format!("Arriendo canario {n:04}"))
        .collect();
    let mut last = None;
    for text in &texts {
        let id = TransactionId::generate();
        let place = Place {
            user,
            entity: Entity::Transaction,
            row: *id.as_uuid(),
        };
        let draft = TransactionDraft {
            id,
            value_date: date!(2026 - 01 - 02),
            kind: TransactionKind::Standard,
            postings: vec![
                ledger::Posting::new(&accounts[0], -100),
                ledger::Posting::new(&accounts[1], 100),
            ],
            sealed: Some(vault.seal(&place, text).await.expect("sealed")),
        };
        work.post(draft.balance().expect("balanced"))
            .await
            .expect("posted");
        last = Some(place);
    }
    work.commit().await.expect("commit");

    let mut dump = container
        .exec(ExecCommand::new(["pg_dump", "--username=sereno", "sereno"]))
        .await
        .expect("run pg_dump");
    let dump = String::from_utf8(dump.stdout_to_vec().await.expect("its output")).expect("text");
    assert!(dump.contains(&user.to_string()), "the copy has their rows");
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .flat_map(|byte| [byte >> 4, byte & 15])
            .filter_map(|digit| char::from_digit(digit.into(), 16))
            .collect::<String>()
    };
    for text in &texts {
        assert!(
            !dump.contains(text) && !dump.contains(&hex(text.as_bytes())),
            "{text}"
        );
    }
    assert!(!dump.contains(&hex(&*opened)));

    let mut work = store.unit_of_work(user).await.expect("begin");
    let (last, saved) = (
        last.expect("a place"),
        work.transactions(999, 1).await.expect("read"),
    );
    let sealed = saved
        .last()
        .and_then(|saved| saved.transaction.sealed())
        .expect("sealed");
    assert_eq!(
        vault.open::<String>(&last, sealed).await.expect("opened"),
        texts[999]
    );

    let again = work.sealed_key().await.expect("read").expect("their key");
    let again = world
        .vault()
        .await
        .open_fingerprint_key(user, &again)
        .await
        .expect("opened");
    let source = || Source::Document(DocumentId::from_uuid(Uuid::nil()));
    assert_eq!(
        SourceKey::new(&again).source(source()),
        SourceKey::new(&opened).source(source())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn no_fingerprint_key_is_like_another() {
    let world = World::start().await;
    let (vault, ana, beto) = (world.vault().await, somebody().user, somebody().user);
    let mut keys = Vec::new();
    for user in [ana, beto] {
        world.admin().create(user).await.expect("a key");
    }
    for user in [ana, ana, beto] {
        let sealed = vault.make_fingerprint_key(user).await.expect("their key");
        keys.push(
            vault
                .open_fingerprint_key(user, &sealed)
                .await
                .expect("opened"),
        );
        let other = if user == ana { beto } else { ana };
        assert!(vault.open_fingerprint_key(other, &sealed).await.is_err());
    }
    assert!(keys[0] != keys[1] && keys[0] != keys[2] && keys[1] != keys[2]);
}
