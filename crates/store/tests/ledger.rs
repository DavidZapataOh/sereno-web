//! The ledger's promises, kept by the code and by the database on its own.
//! Postgres runs in a container (`store::testing`): needs a Docker daemon.

use common::{Currency, Money, UserId};
use ledger::{
    Account, AccountSubtype, BusinessKind, LedgerError, Posting, PurposeId, TransactionDraft,
    TransactionId, TransactionKind,
};
use proptest::{
    prelude::*,
    test_runner::{Config, TestRunner},
};
use sqlx::{PgConnection, PgPool, error::DatabaseError};
use store::{
    NewAccount, NewBusiness, NewContract, Store, StoreError, UnitOfWork,
    testing::{Container, database, pool_as},
};
use time::{Date, Duration, macros::date};
use uuid::Uuid;

const DAY: Date = date!(2026 - 03 - 15);

struct Books {
    user: UserId,
    bank: Account,
    unclassified: Account,
    card: Account,
    dollars: Account,
    envelope: Account,
    unallocated: Account,
}

async fn open(work: &mut UnitOfWork, subtype: AccountSubtype, currency: Currency) -> Account {
    work.open_account(NewAccount {
        subtype,
        currency,
        business_id: None,
        institution: None,
        opened_on: date!(2026 - 01 - 01),
    })
    .await
    .expect("open an account")
}

async fn books(store: &Store) -> Books {
    let user = UserId::new(Uuid::now_v7());
    let mut work = store.unit_of_work(user).await.expect("begin");
    work.create_person(b"sealed").await.expect("person");
    let books = Books {
        user,
        bank: open(&mut work, AccountSubtype::BankDeposit, Currency::COP).await,
        unclassified: open(&mut work, AccountSubtype::Unclassified, Currency::COP).await,
        card: open(&mut work, AccountSubtype::CreditCard, Currency::COP).await,
        dollars: open(&mut work, AccountSubtype::UsdWallet, Currency::USD).await,
        envelope: open(&mut work, AccountSubtype::PurposeEnvelope, Currency::COP).await,
        unallocated: open(&mut work, AccountSubtype::Unallocated, Currency::COP).await,
    };
    work.commit().await.expect("commit");
    books
}

async fn ledger() -> (Container, PgPool, Store) {
    let (container, admin) = database(2).await;
    let store = Store::new(pool_as(&admin, "app_api", 8).await);
    (container, admin, store)
}

fn transfer(from: &Account, to: &Account, amount: i64, value_date: Date) -> TransactionDraft {
    TransactionDraft {
        id: TransactionId::generate(),
        kind: TransactionKind::Standard,
        value_date,
        sealed: None,
        postings: vec![Posting::new(to, amount), Posting::new(from, -amount)],
    }
}

async fn act_as(conn: &mut PgConnection, user: UserId) {
    sqlx::query("SELECT set_config('app.user_id', $1, true)")
        .bind(user.to_string())
        .execute(conn)
        .await
        .expect("set the user");
}

fn sqlstate(error: &sqlx::Error) -> String {
    error
        .as_database_error()
        .and_then(DatabaseError::code)
        .unwrap_or_else(|| panic!("a database error: {error}"))
        .into_owned()
}

#[tokio::test]
async fn a_late_movement_changes_the_past_but_not_what_was_known() {
    let (_container, _admin, store) = ledger().await;
    let books = books(&store).await;
    let january = date!(2026 - 01 - 31);
    let mut work = store.unit_of_work(books.user).await.expect("begin");

    let salary = transfer(&books.unclassified, &books.bank, 500, january);
    let february = work
        .post(salary.balance().expect("balances"))
        .await
        .expect("post");
    let late = transfer(&books.bank, &books.unclassified, 80, january);
    let march = work
        .post(late.balance().expect("balances"))
        .await
        .expect("post");
    assert_eq!((february.sequence, march.sequence), (1, 2));

    let bank = |balances: Vec<(ledger::AccountId, Money)>| {
        balances
            .into_iter()
            .find_map(|(id, amount)| (id == books.bank.id).then_some(amount.amount_minor()))
    };
    let known = work.sequence_at(february.recorded_at).await.expect("read");
    assert_eq!(known, 1);
    assert_eq!(
        bank(work.balances(january, known).await.expect("read")),
        Some(500)
    );
    assert_eq!(
        bank(work.balances(january, 2).await.expect("read")),
        Some(420)
    );
    assert_eq!(
        bank(work.balances(date!(2026 - 01 - 30), 2).await.expect("read")),
        None
    );
}

#[tokio::test]
async fn a_transaction_is_reversed_once_and_a_reversal_never() {
    let (_container, _admin, store) = ledger().await;
    let books = books(&store).await;
    let mut work = store.unit_of_work(books.user).await.expect("begin");
    let purchase = work
        .post(
            transfer(&books.card, &books.unclassified, 90, DAY)
                .balance()
                .expect("balances"),
        )
        .await
        .expect("post");
    work.commit().await.expect("commit");

    // Two at once: one wins.
    let (mut one, mut two) = tokio::try_join!(
        store.unit_of_work(books.user),
        store.unit_of_work(books.user)
    )
    .expect("begin");
    let (one, two) = tokio::join!(
        async {
            let reversal = one.reverse(purchase.id, DAY).await?;
            one.commit().await?;
            Ok::<_, StoreError>(reversal)
        },
        async {
            let reversal = two.reverse(purchase.id, DAY).await?;
            two.commit().await?;
            Ok::<_, StoreError>(reversal)
        }
    );
    let (reversal, error) = match (one, two) {
        (Ok(reversal), Err(error)) | (Err(error), Ok(reversal)) => (reversal, error),
        other => panic!("exactly one must win: {other:?}"),
    };
    assert!(
        matches!(&error, StoreError::Rejected { constraint: Some(rule), .. }
            if rule == "ledger_transaction_user_id_reverses_key"),
        "{error:?}"
    );

    let mut work = store.unit_of_work(books.user).await.expect("begin");
    assert!(
        work.balances(DAY, reversal.sequence)
            .await
            .expect("read")
            .iter()
            .all(|(_, balance)| balance.amount_minor() == 0)
    );
    assert!(matches!(
        work.reverse(reversal.id, DAY).await,
        Err(StoreError::Ledger(LedgerError::ReversalOfReversal))
    ));
}

#[tokio::test]
async fn simultaneous_posts_get_consecutive_numbers() {
    let (_container, _admin, store) = ledger().await;
    let books = books(&store).await;
    let post = |amount| {
        let (store, draft) = (
            store.clone(),
            transfer(&books.card, &books.bank, amount, DAY),
        );
        let user = books.user;
        async move {
            let mut work = store.unit_of_work(user).await.expect("begin");
            let posted = work
                .post(draft.balance().expect("balances"))
                .await
                .expect("post");
            work.commit().await.expect("commit");
            posted
        }
    };
    let posted = tokio::join!(post(1), post(2), post(3), post(4), post(5));
    let mut posted = <[_; 5]>::from(posted);
    posted.sort_by_key(|posted| posted.sequence);
    assert!(posted.iter().map(|posted| posted.sequence).eq(1..=5));
    assert!(posted.is_sorted_by_key(|posted| posted.recorded_at));
}

type Leg<'a> = (ledger::AccountId, &'a str, i64);

#[tokio::test]
async fn the_database_refuses_what_does_not_balance() {
    let (_container, admin, store) = ledger().await;
    let books = books(&store).await;
    let api = pool_as(&admin, "app_api", 1).await;
    let (bank, card) = (books.bank.id, books.card.id);
    let (dollars, envelope) = (books.dollars.id, books.envelope.id);

    let cases: [(&str, Date, Vec<Leg>); 7] = [
        (
            "it does not sum zero",
            DAY,
            vec![(bank, "COP", 100), (card, "COP", -99)],
        ),
        ("a single leg", DAY, vec![(bank, "COP", 100)]),
        ("no legs", DAY, vec![]),
        (
            "pesos against dollars",
            DAY,
            vec![(bank, "COP", 100), (dollars, "USD", -100)],
        ),
        (
            "real money against money set aside",
            DAY,
            vec![(bank, "COP", 100), (envelope, "COP", -100)],
        ),
        (
            "a leg of nothing",
            DAY,
            vec![(bank, "COP", 0), (card, "COP", 0)],
        ),
        (
            "a leg dated another day",
            date!(2026 - 03 - 16),
            vec![(bank, "COP", 100), (card, "COP", -100)],
        ),
    ];
    for (case, legs_on, legs) in cases {
        let mut tx = api.begin().await.expect("begin");
        act_as(&mut tx, books.user).await;
        sqlx::query(
            "INSERT INTO ledger_transaction (user_id, sequence, id, recorded_at, value_date, kind, hash) \
             VALUES ($1, 1, uuidv7(), now(), $2, 'standard', sha256('x'))",
        )
        .bind(books.user.as_uuid())
        .bind(DAY)
        .execute(&mut *tx)
        .await
        .expect("a header alone is checked at commit");
        let (accounts, (currencies, amounts)): (Vec<Uuid>, (Vec<&str>, Vec<i64>)) = legs
            .iter()
            .map(|(account, currency, amount)| (*account.as_uuid(), (*currency, *amount)))
            .unzip();
        let inserted = sqlx::query(
            "INSERT INTO posting (user_id, sequence, position, account_id, currency, amount_minor, value_date) \
             SELECT $1, 1, n, account, currency, amount, $5 \
             FROM unnest($2::uuid[], $3::text[], $4::bigint[]) WITH ORDINALITY AS leg (account, currency, amount, n)",
        )
        .bind(books.user.as_uuid())
        .bind(accounts)
        .bind(currencies)
        .bind(amounts)
        .bind(legs_on)
        .execute(&mut *tx)
        .await;
        let error = match inserted {
            Ok(_) => tx.commit().await.expect_err(case),
            Err(error) => error,
        };
        assert_eq!(sqlstate(&error), "23514", "{case}: {error}");
    }
}

#[tokio::test]
async fn nobody_edits_what_was_posted_and_tampering_shows() {
    let (_container, admin, store) = ledger().await;
    let books = books(&store).await;
    let mut work = store.unit_of_work(books.user).await.expect("begin");
    for amount in 1..=3 {
        let draft = TransactionDraft {
            sealed: Some(vec![7; 40]),
            ..transfer(&books.card, &books.bank, amount, DAY)
        };
        work.post(draft.balance().expect("balances"))
            .await
            .expect("post");
    }
    work.commit().await.expect("commit");

    let verify = async || {
        let mut work = store.unit_of_work(books.user).await.expect("begin");
        work.broken_link().await.expect("verify")
    };
    assert_eq!(verify().await, None);

    // The tables' owner is a superuser here: only the triggers stand in its way.
    for statement in [
        "UPDATE posting SET amount_minor = amount_minor * 2",
        "DELETE FROM posting",
        "UPDATE ledger_transaction SET value_date = '2026-01-01'",
        "DELETE FROM ledger_transaction",
        "TRUNCATE posting",
        "TRUNCATE person CASCADE",
    ] {
        let error = sqlx::query(statement)
            .execute(&admin)
            .await
            .expect_err(statement);
        assert_eq!(sqlstate(&error), "23001", "{statement}: {error}");
    }
    let api = pool_as(&admin, "app_api", 1).await;
    for statement in ["UPDATE posting SET amount_minor = 1", "DELETE FROM posting"] {
        let mut tx = api.begin().await.expect("begin");
        act_as(&mut tx, books.user).await;
        let error = sqlx::query(statement)
            .execute(&mut *tx)
            .await
            .expect_err(statement);
        assert_eq!(sqlstate(&error), "42501", "{statement}: {error}");
    }

    // Balanced legs added later to an old transaction are refused too.
    let error = sqlx::query(
        "INSERT INTO posting (user_id, sequence, position, account_id, currency, amount_minor, value_date) \
         SELECT user_id, sequence, position + 2, account_id, currency, amount_minor, value_date \
         FROM posting WHERE sequence = 1",
    )
    .execute(&admin)
    .await
    .expect_err("a transaction is posted whole");
    assert_eq!(sqlstate(&error), "23514");

    // Someone who can switch the triggers off still breaks the chain.
    for (tamper, undo, broken) in [
        (
            "UPDATE posting SET amount_minor = amount_minor * 2 WHERE sequence = 2",
            "UPDATE posting SET amount_minor = amount_minor / 2 WHERE sequence = 2",
            2,
        ),
        (
            "UPDATE ledger_transaction SET recorded_at = recorded_at - interval '1 day' WHERE sequence = 3",
            "UPDATE ledger_transaction SET recorded_at = recorded_at + interval '1 day' WHERE sequence = 3",
            3,
        ),
        (
            "UPDATE posting SET value_date = '2026-01-15' WHERE sequence = 2 AND position = 1",
            "UPDATE posting SET value_date = '2026-03-15' WHERE sequence = 2",
            2,
        ),
        ("DELETE FROM ledger_transaction WHERE sequence = 1", "", 1),
    ] {
        let mut tx = admin.begin().await.expect("begin");
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "SET LOCAL session_replication_role = replica; {tamper}"
        )))
        .execute(&mut *tx)
        .await
        .expect("tamper");
        tx.commit().await.expect("commit");
        assert_eq!(verify().await, Some(broken), "{tamper}");
        if !undo.is_empty() {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "BEGIN; SET LOCAL session_replication_role = replica; {undo}; COMMIT"
            )))
            .execute(&admin)
            .await
            .expect("undo");
            assert_eq!(verify().await, None);
        }
    }
}

/// The last transactions are the ones a chain alone cannot miss.
#[tokio::test]
async fn losing_or_rewriting_the_end_shows() {
    let (_container, admin, store) = ledger().await;
    let books = books(&store).await;
    let mut work = store.unit_of_work(books.user).await.expect("begin");
    for amount in 1..=3 {
        let draft = transfer(&books.card, &books.bank, amount, DAY);
        work.post(draft.balance().expect("balances"))
            .await
            .expect("post");
    }
    work.commit().await.expect("commit");

    let api = pool_as(&admin, "app_api", 1).await;
    let mut tx = api.begin().await.expect("begin");
    act_as(&mut tx, books.user).await;
    sqlx::query("CREATE TEMP TABLE bait (user_id uuid, sequence bigint, hash bytea)")
        .execute(&mut *tx)
        .await
        .expect("a table of its own");
    for attempt in [
        "UPDATE person SET ledger_sequence = 0",
        "INSERT INTO person (user_id, ledger_sequence) VALUES (current_setting('app.user_id')::uuid, 9)",
        "CREATE TRIGGER bait AFTER INSERT ON bait FOR EACH ROW EXECUTE FUNCTION advance_ledger()",
    ] {
        sqlx::query("SAVEPOINT attempt")
            .execute(&mut *tx)
            .await
            .expect("savepoint");
        let error = sqlx::query(attempt)
            .execute(&mut *tx)
            .await
            .expect_err(attempt);
        assert_eq!(sqlstate(&error), "42501", "{attempt}: {error}");
        sqlx::query("ROLLBACK TO attempt")
            .execute(&mut *tx)
            .await
            .expect("roll back");
    }
    tx.rollback().await.expect("rollback");

    for (tamper, broken) in [
        // Rewritten with links of its own: only the end can tell.
        ("UPDATE person SET ledger_hash = sha256('another')", 3),
        // The end is older than the ledger.
        (
            "UPDATE person SET ledger_sequence = 0, ledger_hash = NULL",
            1,
        ),
        ("UPDATE person SET ledger_sequence = 3", 3),
        (
            "DELETE FROM posting WHERE sequence = 3; DELETE FROM ledger_transaction WHERE sequence = 3",
            3,
        ),
        ("DELETE FROM posting; DELETE FROM ledger_transaction", 1),
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "BEGIN; SET LOCAL session_replication_role = replica; {tamper}; COMMIT"
        )))
        .execute(&admin)
        .await
        .expect("tamper");
        let mut work = store.unit_of_work(books.user).await.expect("begin");
        let found = work.broken_link().await.expect("verify");
        assert_eq!(found, Some(broken), "{tamper}");
    }
}

#[tokio::test]
async fn everything_posted_is_read_back() {
    let (_container, admin, store) = ledger().await;
    let books = books(&store).await;
    let mut work = store.unit_of_work(books.user).await.expect("begin");
    let business = work
        .create_business(NewBusiness {
            kind: BusinessKind::FreelanceForeign,
            ciiu: None,
            issues_e_invoices: false,
        })
        .await
        .expect("business");
    let contract = work
        .create_contract(NewContract {
            business_id: business.id,
            start_on: DAY,
            end_on: None,
        })
        .await
        .expect("contract");
    let trading_usd = open(&mut work, AccountSubtype::FxTrading, Currency::USD).await;
    let trading_cop = open(&mut work, AccountSubtype::FxTrading, Currency::COP).await;
    work.commit().await.expect("commit");
    let purpose = PurposeId::generate();
    sqlx::query(
        "INSERT INTO purpose (user_id, id, kind, envelope_account_id) VALUES ($1, $2, 'dian_tax', $3)",
    )
    .bind(books.user.as_uuid())
    .bind(purpose.as_uuid())
    .bind(books.envelope.id.as_uuid())
    .execute(&admin)
    .await
    .expect("purpose");

    let leg = |account, amount| Posting {
        business_id: Some(business.id),
        category: Some("services.design".into()),
        purpose_id: Some(purpose),
        contract_id: Some(contract.id),
        counterparty_hmac: Some([3; 32]),
        ..Posting::new(account, amount)
    };
    let conversion = TransactionDraft {
        id: TransactionId::generate(),
        kind: TransactionKind::FxConversion,
        value_date: DAY,
        sealed: Some(vec![1, 2, 3]),
        postings: vec![
            leg(&books.dollars, -10_000),
            leg(&trading_usd, 10_000),
            leg(&trading_cop, -39_500_000),
            leg(&books.bank, 39_500_000),
        ],
    }
    .balance()
    .expect("balances");
    let empty_text = TransactionDraft {
        sealed: Some(vec![]),
        ..transfer(&books.card, &books.bank, 1, DAY)
    }
    .balance()
    .expect("balances");

    let mut work = store.unit_of_work(books.user).await.expect("begin");
    for transaction in [&conversion, &empty_text] {
        work.post(transaction.clone()).await.expect("post");
    }
    assert_eq!(work.last_sequence().await.expect("read"), 2);
    let stored: Vec<_> = work
        .transactions(0, 10)
        .await
        .expect("read")
        .into_iter()
        .map(|posted| posted.transaction)
        .collect();
    assert_eq!(stored, [conversion.clone(), empty_text]);
    let balances = work.balances(DAY, 1).await.expect("read");
    for posting in conversion.postings() {
        let expected = Money::new(posting.amount_minor, posting.currency);
        assert!(balances.contains(&(posting.account_id, expected)));
    }
    work.reverse(conversion.id(), DAY).await.expect("reverse");
    assert_eq!(work.broken_link().await.expect("verify"), None);
    work.commit().await.expect("the database agrees");
}

/// What `UnitOfWork::post` never does, tried in plain SQL.
#[tokio::test]
async fn the_database_keeps_numbers_and_reversals_honest() {
    let (_container, admin, store) = ledger().await;
    let books = books(&store).await;
    let mut work = store.unit_of_work(books.user).await.expect("begin");
    let mut posted = Vec::new();
    for amount in [5, 7] {
        let draft = transfer(&books.card, &books.bank, amount, DAY);
        posted.push(
            work.post(draft.balance().expect("balances"))
                .await
                .expect("post"),
        );
    }
    work.reverse(posted[0].id, DAY).await.expect("reverse");
    work.commit().await.expect("commit");

    // Three are posted: 5, 7, and 3 undoes the first.
    let api = pool_as(&admin, "app_api", 1).await;
    let follows = "ledger_transaction_follows_the_last";
    let reverses = "ledger_transaction_reverses_exactly";
    for (case, sequence, recorded_at, undone, amount, rule) in [
        ("a gap", 5_i64, "now", None, 7_i64, follows),
        ("back in time", 4, "2026-01-01", None, 7, follows),
        (
            "never",
            4,
            "infinity",
            None,
            7,
            "ledger_transaction_recorded_at_check",
        ),
        ("another amount", 4, "now", Some(2_i64), -8, reverses),
        ("not the opposite", 4, "now", Some(2), 7, reverses),
        ("a reversal undone", 4, "now", Some(3), 5, reverses),
        (
            "no opposite",
            4,
            "now",
            None,
            i64::MIN,
            "posting_amount_minor_check",
        ),
    ] {
        let mut tx = api.begin().await.expect("begin");
        act_as(&mut tx, books.user).await;
        let header = sqlx::query(
            "INSERT INTO ledger_transaction (user_id, sequence, id, recorded_at, value_date, kind, reverses, hash) \
             VALUES ($1, $2, uuidv7(), $3::text::timestamptz, $4, $5, $6, sha256('x'))",
        )
        .bind(books.user.as_uuid())
        .bind(sequence)
        .bind(recorded_at)
        .bind(DAY)
        .bind(if undone.is_some() { "reversal" } else { "standard" })
        .bind(undone)
        .execute(&mut *tx)
        .await;
        let error = if let Err(error) = header {
            error
        } else {
            let legs = sqlx::query(
                    "INSERT INTO posting (user_id, sequence, position, account_id, currency, amount_minor, value_date) \
                     VALUES ($1, $2, 1, $3, 'COP', $5, $7), ($1, $2, 2, $4, 'COP', $6, $7)",
                )
                .bind(books.user.as_uuid())
                .bind(sequence)
                .bind(books.bank.id.as_uuid())
                .bind(books.card.id.as_uuid())
                .bind(amount)
                .bind(amount.checked_neg().unwrap_or(i64::MAX))
                .bind(DAY)
                .execute(&mut *tx)
                .await;
            match legs {
                Err(error) => error,
                Ok(_) => tx.commit().await.expect_err(case),
            }
        };
        let broken = error
            .as_database_error()
            .and_then(DatabaseError::constraint);
        assert_eq!(broken, Some(rule), "{case}: {error}");
    }
}

#[derive(Debug, Clone)]
enum Operation {
    Post {
        from: usize,
        to: usize,
        amount: i64,
        day: u8,
    },
    SetAside {
        amount: i64,
        day: u8,
    },
    Reverse {
        which: usize,
        day: u8,
    },
}

fn operation() -> impl Strategy<Value = Operation> {
    let amount = 1..=9_000_000_000_000_i64;
    prop_oneof![
        4 => (0..3_usize, 1..3_usize, amount.clone(), 0..60_u8)
            .prop_map(|(from, step, amount, day)| Operation::Post { from, to: (from + step) % 3, amount, day }),
        1 => (amount, 0..60_u8).prop_map(|(amount, day)| Operation::SetAside { amount, day }),
        2 => (any::<prop::sample::Index>(), 0..60_u8)
            .prop_map(|(which, day)| Operation::Reverse { which: which.index(64), day }),
    ]
}

/// Whatever is posted and reversed, in any order, every past state reads the
/// same as a list kept in memory: 256 sequences of up to 80 operations, or as
/// many as `PROPTEST_CASES` says.
#[test]
fn every_past_state_is_reproduced() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let _entered = runtime.enter(); // The container is removed on drop.
    let (_container, _admin, store) = runtime.block_on(ledger());
    let mut runner = TestRunner::new(Config {
        failure_persistence: None,
        ..Config::default()
    });
    runner
        .run(
            &(prop::collection::vec(operation(), 1..80), 0..60_u8),
            |(operations, asked)| {
                runtime.block_on(async {
                    let books = books(&store).await;
                    let real = [&books.bank, &books.unclassified, &books.card];
                    let on = |day: u8| DAY + Duration::days(day.into());
                    let mut work = store.unit_of_work(books.user).await.expect("begin");

                    // Every leg posted, by sequence number, and which numbers can be reversed.
                    let mut legs: Vec<(i64, Date, ledger::AccountId, i64)> = Vec::new();
                    let mut reversible = Vec::new();
                    let mut last = 0;
                    for operation in &operations {
                        let posted = match *operation {
                            Operation::Post {
                                from,
                                to,
                                amount,
                                day,
                            } => {
                                let draft = transfer(real[from], real[to], amount, on(day));
                                let posted = work
                                    .post(draft.balance().expect("balances"))
                                    .await
                                    .expect("post");
                                legs.push((posted.sequence, on(day), real[to].id, amount));
                                legs.push((posted.sequence, on(day), real[from].id, -amount));
                                reversible.push(posted);
                                posted
                            }
                            Operation::SetAside { amount, day } => {
                                let draft = TransactionDraft {
                                    kind: TransactionKind::Allocation,
                                    ..transfer(&books.unallocated, &books.envelope, amount, on(day))
                                };
                                let posted = work
                                    .post(draft.balance().expect("balances"))
                                    .await
                                    .expect("post");
                                legs.push((posted.sequence, on(day), books.envelope.id, amount));
                                legs.push((
                                    posted.sequence,
                                    on(day),
                                    books.unallocated.id,
                                    -amount,
                                ));
                                reversible.push(posted);
                                posted
                            }
                            Operation::Reverse { which, day } => {
                                if reversible.is_empty() {
                                    continue;
                                }
                                let original = reversible.swap_remove(which % reversible.len());
                                let posted =
                                    work.reverse(original.id, on(day)).await.expect("reverse");
                                let undone: Vec<_> = legs
                                    .iter()
                                    .filter(|leg| leg.0 == original.sequence)
                                    .map(|leg| (posted.sequence, on(day), leg.2, -leg.3))
                                    .collect();
                                legs.extend(undone);
                                posted
                            }
                        };
                        last += 1;
                        prop_assert_eq!(posted.sequence, last);
                    }

                    for known in 0..=last {
                        let mut expected = std::collections::BTreeMap::new();
                        for (_, _, account, amount) in legs
                            .iter()
                            .filter(|leg| leg.0 <= known && leg.1 <= on(asked))
                        {
                            *expected.entry(*account.as_uuid()).or_insert(0) += amount;
                        }
                        let answer: std::collections::BTreeMap<Uuid, i64> = work
                            .balances(on(asked), known)
                            .await
                            .expect("read")
                            .into_iter()
                            .map(|(account, amount)| (*account.as_uuid(), amount.amount_minor()))
                            .collect();
                        prop_assert_eq!(answer, expected);
                    }
                    prop_assert_eq!(work.broken_link().await.expect("verify"), None);
                    Ok(())
                })
            },
        )
        .unwrap_or_else(|failure| panic!("{failure}"));
}
