//! What is read from a source is posted once, however many times it arrives.
//! Postgres runs in a container (`store::testing`): needs a Docker daemon.

use std::time::Duration;

use common::{Currency::COP, Money, UserId};
use ledger::{
    Account, AccountSubtype, Extractor, ExtractorKind, Origin, Place, Posting, Reading, Source,
    SourceKey, SourceKind, TransactionDraft, TransactionId, TransactionKind,
};
use proptest::{
    prelude::*,
    test_runner::{Config, TestRunner},
};
use sqlx::PgPool;
use store::{
    NewAccount, Recorded, Store, StoreError, UnitOfWork,
    testing::{Container, database, pool_as},
};
use time::{Date, macros::date};
use uuid::Uuid;

const FIRST: Date = date!(2026 - 01 - 02);
const END: Date = date!(2026 - 12 - 31);
const MAIL: Source<'static> = Source::Email("18f0a");

struct Person {
    store: Store,
    user: UserId,
    bank: Account,
    unclassified: Account,
}

async fn start() -> (Container, PgPool, Store) {
    let (container, admin) = database(1).await;
    let store = Store::new(pool_as(&admin, "app_worker", 4).await);
    (container, admin, store)
}

fn model(version: u32) -> Extractor {
    Extractor {
        kind: ExtractorKind::Model,
        name: "vision".to_owned(),
        version,
    }
}

fn parser(version: u32) -> Extractor {
    Extractor {
        kind: ExtractorKind::Parser,
        name: "nequi".to_owned(),
        version,
    }
}

impl Person {
    async fn create(store: &Store) -> Self {
        let user = UserId::new(Uuid::now_v7());
        let mut work = store.unit_of_work(user).await.expect("begin");
        work.create_person().await.expect("person");
        let bank = open(&mut work, AccountSubtype::BankDeposit).await;
        let unclassified = open(&mut work, AccountSubtype::Unclassified).await;
        work.commit().await.expect("commit");
        Self {
            store: store.clone(),
            user,
            bank,
            unclassified,
        }
    }

    async fn work(&self) -> UnitOfWork {
        self.store.unit_of_work(self.user).await.expect("begin")
    }

    /// A source where `extractor` read an amount on each line, each a day
    /// after the one before.
    fn reading<'a>(
        &self,
        source: Source<'a>,
        extractor: Extractor,
        amounts: &[i64],
    ) -> Reading<'a> {
        let key = SourceKey::new(&[7; 32]);
        let mut day = FIRST;
        let facts = (1..).zip(amounts).map(|(line, &amount)| {
            let transaction = TransactionDraft {
                id: TransactionId::generate(),
                kind: TransactionKind::Standard,
                value_date: day,
                // Encrypted again each time, so never the same bytes.
                sealed: Some(Uuid::now_v7().as_bytes().to_vec()),
                postings: vec![
                    Posting::new(&self.bank, amount),
                    Posting::new(&self.unclassified, -amount),
                ],
            };
            day = day.next_day().expect("a day");
            let place = Place { page: None, line };
            key.fact(place, transaction.balance().expect("balances"), "café")
        });
        Reading {
            source,
            sealed_id: Some(vec![1]),
            extractor,
            facts: facts.collect(),
        }
    }

    async fn read(&self, extractor: Extractor, amounts: &[i64]) -> Recorded {
        let mut work = self.work().await;
        let reading = self.reading(MAIL, extractor, amounts);
        let recorded = work
            .record(reading, &SourceKey::new(&[7; 32]))
            .await
            .expect("record");
        work.commit().await.expect("commit");
        recorded
    }

    /// The number of transactions and what the bank account held on `day`.
    async fn ledger(&self, day: Date, known: i64) -> (i64, i64) {
        let mut work = self.work().await;
        assert_eq!(work.broken_link().await.expect("read"), None);
        let last = work.last_sequence().await.expect("read");
        let balances = work.balances(day, known.min(last)).await.expect("read");
        let bank = balances.into_iter().find(|(id, _)| *id == self.bank.id);
        (
            last,
            bank.map_or(0, |(_, money): (_, Money)| money.amount_minor()),
        )
    }
}

async fn open(work: &mut UnitOfWork, subtype: AccountSubtype) -> Account {
    let account = NewAccount {
        subtype,
        currency: COP,
        business_id: None,
        institution: None,
        opened_on: FIRST,
    };
    work.open_account(account).await.expect("open an account")
}

fn posted(recorded: &Recorded) -> Vec<(usize, i64)> {
    recorded
        .posted
        .iter()
        .map(|(index, posted)| (*index, posted.sequence))
        .collect()
}

#[tokio::test]
async fn reading_a_source_again_writes_nothing() {
    let (_container, _admin, store) = start().await;
    let ana = Person::create(&store).await;
    assert_eq!(
        posted(&ana.read(parser(1), &[500, 500]).await),
        [(0, 1), (1, 2)]
    );
    for version in [1, 2] {
        assert_eq!(
            ana.read(parser(version), &[500, 500]).await,
            Recorded::default()
        );
    }
    assert_eq!(ana.ledger(END, i64::MAX).await, (2, 1_000));

    let beto = Person::create(&store).await;
    assert_eq!(posted(&beto.read(parser(1), &[500]).await), [(0, 1)]);
}

#[tokio::test]
async fn a_better_reading_changes_only_what_it_corrects() {
    let (_container, _admin, store) = start().await;
    let ana = Person::create(&store).await;
    let _ = ana.read(parser(1), &[100, 7, 300]).await;
    let better = ana.read(parser(2), &[100, 70, 300]).await;
    assert_eq!(
        (posted(&better), &better.reversed),
        (vec![(1, 5)], &vec![2])
    );
    assert_eq!(ana.ledger(END, i64::MAX).await, (5, 470));
    // Undone on its own day, and what was known before is still told.
    let second = FIRST.next_day().expect("a day");
    assert_eq!(ana.ledger(second, i64::MAX).await.1, 170);
    assert_eq!(ana.ledger(second, 3).await.1, 107);

    let mut work = ana.work().await;
    let mut origin = async |sequence| work.origin(sequence).await.expect("read");
    let expected = |version, line| Origin {
        source: SourceKind::Email,
        document: None,
        sealed_id: Some(vec![1]),
        extractor: parser(version),
        place: Place { page: None, line },
    };
    assert_eq!(origin(3).await, Some(expected(1, 3)));
    assert_eq!(
        origin(4).await,
        Some(expected(2, 2)),
        "the reading that undid it"
    );
    assert_eq!(origin(5).await, Some(expected(2, 2)));

    // What it corrected before does not stand in the way of saying it again.
    assert_eq!(posted(&ana.read(parser(3), &[100, 7, 300]).await), [(1, 7)]);
    assert_eq!(ana.ledger(END, i64::MAX).await.1, 407);
}

#[tokio::test]
async fn a_worse_reading_never_undoes_a_better_one() {
    let (_container, _admin, store) = start().await;
    let ana = Person::create(&store).await;
    let _ = ana.read(model(1), &[900]).await;
    let _ = ana.read(parser(1), &[500]).await;
    let _ = ana.read(parser(3), &[500]).await;
    let mut other = parser(9);
    other.name = "daviplata".to_owned();
    for (extractor, amount) in [
        (model(1), 900),
        (model(2), 900),
        (parser(2), 800),
        (parser(3), 800),
        (other, 800),
    ] {
        assert_eq!(ana.read(extractor, &[amount]).await, Recorded::default());
    }
    assert_eq!(ana.ledger(END, i64::MAX).await, (3, 500));
}

#[tokio::test]
async fn what_the_person_reversed_does_not_come_back() {
    let (_container, _admin, store) = start().await;
    let ana = Person::create(&store).await;
    let first = ana.read(parser(1), &[500, 600]).await;
    let mut work = ana.work().await;
    work.reverse(first.posted[0].1.id, END)
        .await
        .expect("reverse");
    work.commit().await.expect("commit");
    assert_eq!(ana.read(parser(2), &[500, 600]).await, Recorded::default());
    let corrected = ana.read(parser(3), &[700, 600]).await;
    assert_eq!(
        corrected,
        Recorded {
            ask: vec![0],
            ..Recorded::default()
        }
    );
    assert_eq!(ana.ledger(END, i64::MAX).await, (3, 600));
}

#[tokio::test]
async fn a_second_reading_waits_for_the_first_to_end() {
    let (_container, _admin, store) = start().await;
    let ana = Person::create(&store).await;
    let mut first = ana.work().await;
    let reading = ana.reading(MAIL, parser(1), &[500]);
    let _ = first
        .record(reading, &SourceKey::new(&[7; 32]))
        .await
        .expect("record");
    let commit = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        first.commit().await.expect("commit");
    };
    let second = ana.read(parser(1), &[500]);
    assert_eq!(tokio::join!(second, commit).0, Recorded::default());
    assert_eq!(ana.ledger(END, i64::MAX).await, (1, 500));
}

#[tokio::test]
async fn the_database_keeps_origins_whole_and_unchanged() {
    let (_container, admin, store) = start().await;
    let ana = Person::create(&store).await;
    let mut nameless = ana.reading(MAIL, parser(1), &[500]);
    nameless.sealed_id = None;
    let refused = ana
        .work()
        .await
        .record(nameless, &SourceKey::new(&[7; 32]))
        .await;
    assert!(
        matches!(refused, Err(StoreError::Rejected { .. })),
        "an email that cannot be found"
    );

    let _ = ana.read(parser(1), &[500]).await;
    for table in ["origin", "source_reading"] {
        for change in [
            format!("UPDATE {table} SET source_hmac = source_hmac"),
            format!("DELETE FROM {table}"),
            format!("TRUNCATE {table} CASCADE"),
        ] {
            let error = sqlx::raw_sql(sqlx::AssertSqlSafe(change.clone()))
                .execute(&admin)
                .await;
            let error = error.expect_err(&change);
            let code = error
                .as_database_error()
                .and_then(|error| error.code().map(|code| code.to_string()));
            assert_eq!(code.as_deref(), Some("23001"), "{change}");
        }
    }
}

/// Whatever the order and the repetitions, the ledger ends as if only the
/// best extractor had read the source once.
#[test]
fn the_order_of_arrival_does_not_matter() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let _entered = runtime.enter(); // The container is removed on drop.
    let (_container, _admin, store) = runtime.block_on(start());
    let extractors = [model(1), model(2), parser(1), parser(2), parser(3)];
    let amounts = prop::collection::vec(prop::collection::vec(1..4_i64, 0..5), extractors.len());
    let order = prop::collection::vec(0..extractors.len(), 1..12);
    TestRunner::new(Config::with_cases(64))
        .run(&(amounts, order), |(amounts, order)| {
            let total = runtime.block_on(async {
                let ana = Person::create(&store).await;
                for &index in &order {
                    let _ = ana.read(extractors[index].clone(), &amounts[index]).await;
                }
                ana.ledger(END, i64::MAX).await.1
            });
            let best = order.iter().max().expect("one at least");
            prop_assert_eq!(total, amounts[*best].iter().sum::<i64>());
            Ok(())
        })
        .expect("every order ends the same");
}
