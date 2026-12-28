//! Postgres runs in a container (`store::testing`): needs a Docker daemon.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use common::{Currency, UserId};
use ledger::{AccountSubtype, Posting, TransactionDraft, TransactionId, TransactionKind};
use sqlx::{PgPool, migrate::Migrator, postgres::PgConnectOptions};
use store::{
    NewAccount, Store, UnitOfWork,
    migrate::{self, MigrateError},
    testing::{Container, database, pool_as, server},
};
use time::macros::date;
use uuid::Uuid;

const BOOTSTRAP: &str = include_str!("../../../infra/scripts/db-bootstrap.sql");
const ROLES: [&str; 5] = [
    "app_api",
    "app_worker",
    "erasure",
    "migrator",
    "restore_validator",
];

async fn session_for(pool: &PgPool) -> PgPool {
    migrate::session((*pool.connect_options()).clone())
        .await
        .expect("migration session")
}

async fn show(pool: &PgPool, setting: &str) -> String {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SHOW {setting}")))
        .fetch_one(pool)
        .await
        .expect("show")
}

fn sqlstate(error: &sqlx::Error) -> Option<String> {
    error
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::code)
        .map(Into::into)
}

#[tokio::test]
async fn migration_session_uses_lock_and_statement_timeouts() {
    let (_container, pool) = database(1).await;
    let session = session_for(&pool).await;

    assert_eq!(show(&session, "lock_timeout").await, "3s");
    assert_eq!(show(&session, "statement_timeout").await, "10min");
}

#[tokio::test]
async fn blocked_ddl_aborts_within_lock_timeout() {
    let (_container, pool) = database(2).await;
    let mut reader = pool.begin().await.expect("begin");
    sqlx::query("SELECT count(*) FROM cost_counter")
        .execute(&mut *reader)
        .await
        .expect("hold ACCESS SHARE until the transaction ends");

    let session = session_for(&pool).await;
    let start = Instant::now();
    let error = sqlx::query("ALTER TABLE cost_counter ADD COLUMN note text")
        .execute(&session)
        .await
        .expect_err("ACCESS EXCLUSIVE waits behind the reader");

    assert_eq!(sqlstate(&error).as_deref(), Some("55P03"), "{error}");
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "{:?}",
        start.elapsed()
    );
    reader.rollback().await.expect("rollback");
}

#[tokio::test]
async fn a_retried_concurrent_index_replaces_the_invalid_one() {
    let (_container, options) = server().await;
    let pool = PgPool::connect_with(options.clone())
        .await
        .expect("connect");
    let fixture = Migrator::new(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/concurrent-index"
    )))
    .await
    .expect("fixture migrations");

    // The unique index cannot be built over the fixture's duplicate rows.
    let failed = migrate::apply(&fixture, options.clone())
        .await
        .expect_err("duplicates fail the build");
    assert!(matches!(failed, MigrateError::Migrate(_)), "{failed}");
    let valid: Option<bool> = sqlx::query_scalar(
        "SELECT indisvalid FROM pg_index WHERE indexrelid = to_regclass('signup_email_key')",
    )
    .fetch_optional(&pool)
    .await
    .expect("index state");
    assert_eq!(
        valid,
        Some(false),
        "the failed build leaves an INVALID index"
    );

    sqlx::query("DELETE FROM signup WHERE id = 2")
        .execute(&pool)
        .await
        .expect("remove the duplicate");
    migrate::apply(&fixture, options)
        .await
        .expect("the retry builds the index");

    let valid: Option<bool> = sqlx::query_scalar(
        "SELECT indisvalid FROM pg_index WHERE indexrelid = to_regclass('signup_email_key')",
    )
    .fetch_optional(&pool)
    .await
    .expect("index state");
    assert_eq!(valid, Some(true));
}

async fn index_valid(pool: &PgPool, name: &str) -> Option<bool> {
    sqlx::query_scalar("SELECT indisvalid FROM pg_index WHERE indexrelid = to_regclass($1)")
        .bind(name)
        .fetch_optional(pool)
        .await
        .expect("index state")
}

#[tokio::test]
async fn a_build_that_finishes_during_the_run_keeps_its_index() {
    let (_container, pool) = database(3).await;
    sqlx::raw_sql(
        "CREATE TABLE signup (id int PRIMARY KEY, email text NOT NULL); \
         INSERT INTO signup VALUES (1, 'ana@example.com');",
    )
    .execute(&pool)
    .await
    .expect("table");
    // An open write makes the concurrent build wait, its index still invalid.
    let mut writer = pool.begin().await.expect("begin");
    sqlx::query("UPDATE signup SET email = email WHERE id = 1")
        .execute(&mut *writer)
        .await
        .expect("write");
    let build = tokio::spawn({
        let pool = pool.clone();
        async move {
            sqlx::raw_sql("CREATE INDEX CONCURRENTLY signup_email_idx ON signup (email)")
                .execute(&pool)
                .await
        }
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        while index_valid(&pool, "signup_email_idx").await != Some(false) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the build starts");

    // The build ends while the run is under way, well inside the lock timeout.
    let run = tokio::spawn(migrate::run_migrations((*pool.connect_options()).clone()));
    tokio::time::sleep(Duration::from_millis(500)).await;
    writer.commit().await.expect("commit");

    build
        .await
        .expect("join")
        .expect("the build finishes undisturbed");
    run.await
        .expect("join")
        .expect("a build in progress is no leftover");
    assert_eq!(index_valid(&pool, "signup_email_idx").await, Some(true));
}

#[tokio::test]
async fn a_second_run_waits_for_the_first_before_touching_indexes() {
    use sqlx::{Connection as _, PgConnection, migrate::Migrate as _};

    let (_container, pool) = database(1).await;
    let options = (*pool.connect_options()).clone();
    sqlx::raw_sql(
        "CREATE TABLE signup (id int PRIMARY KEY, email text NOT NULL); \
         INSERT INTO signup VALUES (1, 'ana@example.com'), (2, 'ana@example.com');",
    )
    .execute(&pool)
    .await
    .expect("table");
    sqlx::raw_sql("CREATE UNIQUE INDEX CONCURRENTLY signup_email_key ON signup (email)")
        .execute(&pool)
        .await
        .expect_err("duplicates leave an invalid index");

    // The first run, holding the migrations lock.
    let mut first = PgConnection::connect_with(&options).await.expect("connect");
    first.lock().await.expect("migrations lock");

    let error = migrate::run_migrations(options.clone())
        .await
        .expect_err("the second run gives up on the lock");
    match &error {
        MigrateError::Migrate(sqlx::migrate::MigrateError::Execute(error)) => {
            assert_eq!(sqlstate(error).as_deref(), Some("55P03"), "{error}");
        }
        other => panic!("{other}"),
    }
    assert_eq!(
        index_valid(&pool, "signup_email_key").await,
        Some(false),
        "nothing is dropped outside the lock"
    );

    first.close().await.expect("release the lock");
    migrate::run_migrations(options)
        .await
        .expect("the next run");
    assert_eq!(index_valid(&pool, "signup_email_key").await, None);
}

#[tokio::test]
async fn a_batched_backfill_commits_each_batch() {
    let (_container, options) = server().await;
    let fixture = Migrator::new(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/backfill"
    )))
    .await
    .expect("fixture migrations");

    migrate::apply(&fixture, options.clone())
        .await
        .expect("a DO block that commits runs as a no-transaction migration");

    let pool = PgPool::connect_with(options).await.expect("connect");
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM account WHERE country IS NULL")
        .fetch_one(&pool)
        .await
        .expect("count");
    assert_eq!(left, 0);
}

/// A database prepared like RDS by `db-bootstrap.sql`, not yet migrated,
/// and the options of `migrator`, which is neither superuser nor able to
/// create roles.
async fn bootstrapped() -> (Container, PgPool, PgConnectOptions) {
    let (container, admin_options) = server().await;
    let admin = PgPool::connect_with(admin_options.clone())
        .await
        .expect("connect as superuser");
    for _ in 0..2 {
        sqlx::raw_sql(BOOTSTRAP)
            .execute(&admin)
            .await
            .expect("the bootstrap runs, and runs again");
    }
    // RDS signs migrator in with IAM tokens; locally a password stands in.
    sqlx::query("ALTER ROLE migrator PASSWORD 'migrator'")
        .execute(&admin)
        .await
        .expect("password");
    let migrator = admin_options.username("migrator").password("migrator");
    (container, admin, migrator)
}

#[tokio::test]
async fn autovacuum_does_not_hold_a_leftover_index_back() {
    let (_container, admin, migrator) = bootstrapped().await;
    // Autovacuum looks for work every second instead of every minute.
    for statement in [
        "ALTER SYSTEM SET autovacuum_naptime = '1s'",
        "SELECT pg_reload_conf()",
    ] {
        sqlx::query(statement)
            .execute(&admin)
            .await
            .expect("configure autovacuum");
    }
    let as_migrator = PgPool::connect_with(migrator.clone())
        .await
        .expect("connect as migrator");
    // Vacuumed at the slowest cost settings, so the worker holds its lock for a while.
    sqlx::raw_sql(
        "CREATE TABLE churn (id int, email text) WITH (autovacuum_vacuum_threshold = 0, \
         autovacuum_vacuum_scale_factor = 0, autovacuum_vacuum_cost_delay = 100, \
         autovacuum_vacuum_cost_limit = 1); \
         INSERT INTO churn SELECT id, 'ana@example.com' FROM generate_series(1, 20000) AS id;",
    )
    .execute(&as_migrator)
    .await
    .expect("table");
    sqlx::raw_sql("CREATE UNIQUE INDEX CONCURRENTLY churn_email_key ON churn (email)")
        .execute(&as_migrator)
        .await
        .expect_err("duplicates leave an invalid index");
    sqlx::query("DELETE FROM churn")
        .execute(&as_migrator)
        .await
        .expect("dead rows for autovacuum");
    as_migrator.close().await;

    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let vacuuming: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT FROM pg_locks l JOIN pg_stat_activity a ON a.pid = l.pid \
                 WHERE a.backend_type = 'autovacuum worker' AND l.relation = 'churn'::regclass \
                 AND l.mode = 'ShareUpdateExclusiveLock')",
            )
            .fetch_one(&admin)
            .await
            .expect("activity");
            if vacuuming {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("autovacuum takes the table");

    // The drop waits on the worker, which autovacuum cancels for it.
    migrate::run_migrations(migrator)
        .await
        .expect("the run drops the leftover");
    assert_eq!(index_valid(&admin, "churn_email_key").await, None);
}

#[tokio::test]
async fn bootstrap_lets_a_non_superuser_migrator_apply_every_migration() {
    let (_container, admin, migrator) = bootstrapped().await;

    let flags: (bool, bool, bool, bool) = sqlx::query_as(
        "SELECT rolsuper, rolcreaterole, rolcreatedb, rolbypassrls FROM pg_roles WHERE rolname = 'migrator'",
    )
    .fetch_one(&admin)
    .await
    .expect("migrator");
    assert_eq!(flags, (false, false, false, false));
    let reads_activity: bool =
        sqlx::query_scalar("SELECT pg_has_role('migrator', 'pg_read_all_stats', 'MEMBER')")
            .fetch_one(&admin)
            .await
            .expect("membership");
    assert!(
        reads_activity,
        "migrator tells autovacuum from index builds"
    );

    migrate::run_migrations(migrator.clone())
        .await
        .expect("migrator applies every migration");
    migrate::run_migrations(migrator.clone())
        .await
        .expect("and finds nothing left the second time");

    let owner: String =
        sqlx::query_scalar("SELECT tableowner FROM pg_tables WHERE tablename = 'recovery_marker'")
            .fetch_one(&admin)
            .await
            .expect("owner");
    assert_eq!(owner, "migrator");

    let as_migrator = PgPool::connect_with(migrator.clone())
        .await
        .expect("connect as migrator");
    sqlx::query("CALL partman.run_maintenance_proc()")
        .execute(&as_migrator)
        .await
        .expect("pg_cron runs partition maintenance as migrator");
    store::MIGRATOR
        .undo(&as_migrator, 0)
        .await
        .expect("migrator reverts every migration");
    as_migrator.close().await;
    migrate::run_migrations(migrator)
        .await
        .expect("and applies them again");
}

#[tokio::test]
async fn transactions_posted_before_the_ledger_end_was_kept_have_one() {
    let (_container, admin, migrator) = bootstrapped().await;
    migrate::run_migrations(migrator.clone())
        .await
        .expect("migrate");
    let as_migrator = PgPool::connect_with(migrator.clone())
        .await
        .expect("connect as migrator");
    store::MIGRATOR.undo(&as_migrator, 4).await.expect("undo");
    as_migrator.close().await;

    let store = Store::new(pool_as(&admin, "app_api", 1).await);
    let user = UserId::new(Uuid::now_v7());
    let day = date!(2026 - 03 - 15);
    // Not `create_person`: it writes to tables that are not there yet.
    sqlx::query("INSERT INTO person (user_id) VALUES ($1)")
        .bind(user.as_uuid())
        .execute(&admin)
        .await
        .expect("person");
    let mut work = store.unit_of_work(user).await.expect("begin");
    let cash = work
        .open_account(NewAccount {
            subtype: AccountSubtype::Cash,
            currency: Currency::COP,
            business_id: None,
            institution: None,
            opened_on: day,
        })
        .await
        .expect("account");
    let post = async |work: &mut UnitOfWork| {
        let draft = TransactionDraft {
            id: TransactionId::generate(),
            kind: TransactionKind::Standard,
            value_date: day,
            sealed: None,
            postings: vec![Posting::new(&cash, 1), Posting::new(&cash, -1)],
        };
        work.post(draft.balance().expect("balances"))
            .await
            .expect("post")
            .sequence
    };
    post(&mut work).await;
    post(&mut work).await;
    work.commit().await.expect("commit");

    migrate::run_migrations(migrator)
        .await
        .expect("migrate again");
    let mut work = store.unit_of_work(user).await.expect("begin");
    assert_eq!(work.broken_link().await.expect("verify"), None);
    assert_eq!(post(&mut work).await, 3);
    assert_eq!(work.broken_link().await.expect("verify"), None);
}

#[tokio::test]
async fn bootstrap_creates_iam_login_roles() {
    let logins = |pool: PgPool| async move {
        let roles: Vec<(String, bool)> = sqlx::query_as(
            "SELECT rolname::text, rolcanlogin FROM pg_roles WHERE rolname = ANY($1) ORDER BY rolname",
        )
        .bind(ROLES)
        .fetch_all(&pool)
        .await
        .expect("roles");
        roles
    };
    let every_role_logs_in = ROLES.map(|role| (role.to_owned(), true));

    // Before any migration: the bootstrap creates the roles.
    let (_fresh, admin, _migrator) = bootstrapped().await;
    assert_eq!(logins(admin).await, every_role_logs_in);

    // After migrations created some NOLOGIN: the bootstrap lets them sign in.
    let (_migrated, pool) = database(1).await;
    sqlx::raw_sql(BOOTSTRAP)
        .execute(&pool)
        .await
        .expect("bootstrap after the migrations");
    assert_eq!(logins(pool).await, every_role_logs_in);
}

#[tokio::test]
async fn restore_validator_reads_the_marker_the_history_and_the_ledgers_only() {
    let (_container, pool) = database(1).await;
    let mut tx = pool.begin().await.expect("begin");
    sqlx::query("SET LOCAL ROLE restore_validator")
        .execute(&mut *tx)
        .await
        .expect("set role");

    sqlx::query("SELECT written_at FROM recovery_marker")
        .execute(&mut *tx)
        .await
        .expect("reads the marker");
    sqlx::query("SELECT max(version) FROM _sqlx_migrations")
        .execute(&mut *tx)
        .await
        .expect("reads the migration history");
    let write = sqlx::query("INSERT INTO recovery_marker (id, written_at) VALUES (1, now())")
        .execute(&mut *tx)
        .await
        .expect_err("no INSERT grant");
    assert_eq!(sqlstate(&write).as_deref(), Some("42501"));
    tx.rollback().await.expect("rollback");

    let allowed: Vec<(String, String)> = sqlx::query_as(
        "SELECT table_name::text, string_agg(DISTINCT privilege_type, ',') \
         FROM information_schema.column_privileges WHERE grantee = 'restore_validator' GROUP BY 1 ORDER BY 1",
    )
    .fetch_all(&pool)
    .await
    .expect("grants");
    let tables = [
        "_sqlx_migrations",
        "account",
        "ledger_transaction",
        "person",
        "posting",
        "recovery_marker",
    ];
    assert_eq!(
        allowed,
        tables.map(|table| (table.to_owned(), "SELECT".to_owned()))
    );
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT table_name || '.' || column_name FROM information_schema.column_privileges \
         WHERE grantee = 'restore_validator' AND table_name IN ('person', 'account') ORDER BY 1",
    )
    .fetch_all(&pool)
    .await
    .expect("grants");
    assert_eq!(
        columns,
        [
            "account.id",
            "account.kind",
            "account.user_id",
            "person.ledger_hash",
            "person.ledger_sequence",
            "person.user_id",
        ]
    );
}

#[tokio::test]
async fn marker_down_migration_drops_the_table() {
    let (_container, pool) = database(1).await;

    store::MIGRATOR.undo(&pool, 1).await.expect("undo 0002");

    let table: Option<String> = sqlx::query_scalar("SELECT to_regclass('recovery_marker')::text")
        .fetch_one(&pool)
        .await
        .expect("inspect");
    assert_eq!(table, None);
    store::MIGRATOR.run(&pool).await.expect("0002 re-applies");
}
