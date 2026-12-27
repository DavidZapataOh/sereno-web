//! What the database itself refuses, whoever asks. Postgres runs in a
//! container (`store::testing`): needs a Docker daemon.

use std::collections::BTreeSet;

use ledger::{
    AccountKind, AccountSubtype, BusinessKind, ContractStatus, ExtractorKind, SourceKind,
    TransactionKind, WithholdingProfile,
};
use sqlx::{AssertSqlSafe, PgConnection, PgPool, error::DatabaseError};
use store::testing::{Container, database, pool_as};

const ANA: &str = "01934f5e-0000-7000-8000-00000000000a";
const BETO: &str = "01934f5e-0000-7000-8000-00000000000b";

/// Tables with a `user_id` and no row-level security: ids and counters only.
const WITHOUT_RLS: &str = "cost_counter";

/// Ana, with one row in every table, and Beto, with a business.
const SEED: &str = "
SELECT set_config('app.user_id', '01934f5e-0000-7000-8000-00000000000b', true);
INSERT INTO person (user_id) VALUES ('01934f5e-0000-7000-8000-00000000000b');
INSERT INTO business (user_id, id, kind) VALUES
  ('01934f5e-0000-7000-8000-00000000000b', '01934f5e-0000-7000-8000-0000000000b1', 'retail');

SELECT set_config('app.user_id', '01934f5e-0000-7000-8000-00000000000a', true);
INSERT INTO person (user_id, document_type, document_number_hmac, nit_last_two) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', 'cc', sha256('ana'), '07');
INSERT INTO person_key (user_id, sealed) VALUES ('01934f5e-0000-7000-8000-00000000000a', decode(repeat('01', 33), 'hex'));
INSERT INTO person_tax_profile (user_id, valid_from, tax_residence, regime, vat_responsible) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', '2026-01-01', 'CO', 'ordinary', false);
INSERT INTO business (user_id, id, kind) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', '01934f5e-0000-7000-8000-0000000000a1', 'ops_contracting');
INSERT INTO account (user_id, id, subtype, currency, opened_on) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', '01934f5e-0000-7000-8000-0000000000a2', 'purpose_envelope', 'COP', '2026-01-01');
INSERT INTO account (user_id, id, subtype, currency, opened_on) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', '01934f5e-0000-7000-8000-0000000000ac', 'bank_deposit', 'COP', '2026-01-01');
INSERT INTO contract (user_id, id, business_id, start_on, end_on) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', '01934f5e-0000-7000-8000-0000000000a3', '01934f5e-0000-7000-8000-0000000000a1', '2026-01-15', '2026-12-15');
INSERT INTO contract_term (user_id, contract_id, valid_from, currency, monthly_value_minor, withholding_profile, arl_risk_class) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', '01934f5e-0000-7000-8000-0000000000a3', '2026-01-15', 'COP', 450000000, 'art_383', 1);
INSERT INTO document (user_id, id, kind, object_key, content_hmac, byte_size) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', '01934f5e-0000-7000-8000-0000000000a4', 'bank_statement', 'documents/a4', sha256('statement'), 1);
INSERT INTO purpose (user_id, id, kind, envelope_account_id) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', '01934f5e-0000-7000-8000-0000000000a5', 'dian_tax', '01934f5e-0000-7000-8000-0000000000a2');
INSERT INTO obligation (user_id, id, kind, period, due_on) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', '01934f5e-0000-7000-8000-0000000000a6', 'income_tax', '[2026-01-01,2027-01-01)', '2027-08-12');
INSERT INTO receivable (user_id, id, contract_id, amount_minor, currency, issued_on) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', '01934f5e-0000-7000-8000-0000000000a7', '01934f5e-0000-7000-8000-0000000000a3', 1, 'COP', '2026-02-01');
INSERT INTO finding (user_id, id, detector, estimated_minor, currency) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', '01934f5e-0000-7000-8000-0000000000a8', 'duplicate_fee', 1, 'COP');
INSERT INTO finding_evidence (user_id, finding_id, kind, ref_id) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', '01934f5e-0000-7000-8000-0000000000a8', 'document', '01934f5e-0000-7000-8000-0000000000a4');
INSERT INTO pass (user_id, id, plan, valid_during) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', '01934f5e-0000-7000-8000-0000000000a9', 'monthly', '[2026-01-01 00:00-05,2026-02-01 00:00-05)');
INSERT INTO payment (user_id, id, pass_id, gateway, gateway_reference, amount_minor, currency) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', '01934f5e-0000-7000-8000-0000000000aa', '01934f5e-0000-7000-8000-0000000000a9', 'gateway', 'ref-1', 1, 'COP');
INSERT INTO refund (user_id, payment_id, reason, amount_minor) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', '01934f5e-0000-7000-8000-0000000000aa', 'user_request', 1);
INSERT INTO referral (user_id, referred_user_id, code) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', '01934f5e-0000-7000-8000-00000000000b', 'ANA');
INSERT INTO ledger_transaction (user_id, sequence, id, recorded_at, value_date, kind, hash) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', 1, '01934f5e-0000-7000-8000-0000000000ad', now(), '2026-01-02', 'standard', sha256('link'));
INSERT INTO posting (user_id, sequence, position, account_id, currency, amount_minor, value_date) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', 1, 1, '01934f5e-0000-7000-8000-0000000000ac', 'COP', 1, '2026-01-02'),
  ('01934f5e-0000-7000-8000-00000000000a', 1, 2, '01934f5e-0000-7000-8000-0000000000ac', 'COP', -1, '2026-01-02');
INSERT INTO source_reading (user_id, source_hmac, number, source, document_id, extractor_kind, extractor, extractor_version) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', sha256('source'), 1, 'document', '01934f5e-0000-7000-8000-0000000000a4', 'parser', 'nequi', 1);
INSERT INTO origin (user_id, sequence, source_hmac, reading, page, line, content_hmac) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', 1, sha256('source'), 1, 1, 1, sha256('content'));
INSERT INTO ledger_transaction (user_id, sequence, id, recorded_at, value_date, kind, hash) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', 2, '01934f5e-0000-7000-8000-0000000000ae', now(), '2026-01-02', 'standard', sha256('link')),
  ('01934f5e-0000-7000-8000-00000000000a', 3, '01934f5e-0000-7000-8000-0000000000af', now(), '2026-01-02', 'internal_transfer', sha256('link'));
INSERT INTO posting (user_id, sequence, position, account_id, currency, amount_minor, value_date) VALUES
  ('01934f5e-0000-7000-8000-00000000000a', 2, 1, '01934f5e-0000-7000-8000-0000000000ac', 'COP', 1, '2026-01-02'),
  ('01934f5e-0000-7000-8000-00000000000a', 2, 2, '01934f5e-0000-7000-8000-0000000000ac', 'COP', -1, '2026-01-02'),
  ('01934f5e-0000-7000-8000-00000000000a', 3, 1, '01934f5e-0000-7000-8000-0000000000ac', 'COP', 1, '2026-01-02'),
  ('01934f5e-0000-7000-8000-00000000000a', 3, 2, '01934f5e-0000-7000-8000-0000000000ac', 'COP', -1, '2026-01-02');
INSERT INTO classification (user_id, sequence, about, other_side, decided_by) VALUES ('01934f5e-0000-7000-8000-00000000000a', 3, 1, 2, 'rule');
INSERT INTO rejected_transfer (user_id, left_sequence, arrived_sequence) VALUES ('01934f5e-0000-7000-8000-00000000000a', 1, 2);
INSERT INTO account_identifier (user_id, identifier_hmac, account_id) VALUES ('01934f5e-0000-7000-8000-00000000000a', sha256('phone'), '01934f5e-0000-7000-8000-0000000000ac');
";

/// A seeded database: its superuser's pool, and one signed in as `app_api`.
async fn seeded() -> (Container, PgPool, PgPool) {
    let (container, admin) = database(2).await;
    let api = pool_as(&admin, "app_api", 1).await;
    let mut tx = api.begin().await.expect("begin");
    sqlx::raw_sql(SEED)
        .execute(&mut *tx)
        .await
        .expect("app_api seeds every table");
    tx.commit().await.expect("commit");
    (container, admin, api)
}

async fn act_as(conn: &mut PgConnection, user: &str) {
    sqlx::query("SELECT set_config('app.user_id', $1, true)")
        .bind(user)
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

/// Every table that holds a user's rows.
async fn user_tables(admin: &PgPool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT c.relname::text FROM pg_class c \
         JOIN pg_attribute a ON a.attrelid = c.oid AND a.attname = 'user_id' \
         WHERE c.relnamespace = 'public'::regnamespace AND c.relkind IN ('r', 'p') \
           AND NOT c.relispartition AND c.relname <> $1 ORDER BY 1",
    )
    .bind(WITHOUT_RLS)
    .fetch_all(admin)
    .await
    .expect("list tables")
}

#[tokio::test]
async fn broken_rules_are_rejected_with_their_sqlstate() {
    let (_container, _admin, api) = seeded().await;
    let account = "INSERT INTO account (user_id, subtype, currency, opened_on, closed_on, business_id, institution_code)";
    let term = "INSERT INTO contract_term (user_id, contract_id, valid_from, currency, monthly_value_minor, withholding_profile, arl_risk_class) \
         VALUES ($A, '01934f5e-0000-7000-8000-0000000000a3',";
    let cases = [
        // Another user's row cannot be pointed at.
        ("23503", format!("{account} VALUES ($A, 'cash', 'COP', '2026-01-01', NULL, '01934f5e-0000-7000-8000-0000000000b1', NULL)")),
        ("23503", format!("{account} VALUES ($A, 'cash', 'EUR', '2026-01-01', NULL, NULL, NULL)")),
        ("23503", format!("{account} VALUES ($A, 'cash', 'COP', '2026-01-01', NULL, NULL, 'unknown')")),
        ("23514", format!("{account} VALUES ($A, 'cash', 'COP', '2026-01-02', '2026-01-01', NULL, NULL)")),
        ("23502", format!("{account} VALUES ($A, 'piggy_bank', 'COP', '2026-01-01', NULL, NULL, NULL)")),
        // A card is a liability; nobody can file it as anything else.
        ("428C9", "INSERT INTO account (user_id, subtype, kind, currency, opened_on) VALUES ($A, 'credit_card', 'asset', 'COP', '2026-01-01')".into()),
        ("23505", format!("{term} '2026-01-15', 'COP', 1, 'fees', 1)")),
        ("23514", format!("{term} '2027-06-01', 'COP', 0, 'fees', 1)")),
        ("23514", format!("{term} '2027-06-01', 'COP', 1, 'fees', 6)")),
        ("23514", format!("{term} '2027-06-01', 'COP', 1, 'other', 1)")),
        ("23514", format!("{account} VALUES ($A, 'usd_wallet', 'COP', '2026-01-01', NULL, NULL, NULL)")),
        // Money is set aside in an envelope of its own, in its currency.
        ("23503", "INSERT INTO purpose (user_id, kind, envelope_account_id) VALUES ($A, 'goal', '01934f5e-0000-7000-8000-0000000000ac')".into()),
        ("23505", "INSERT INTO purpose (user_id, kind, envelope_account_id) VALUES ($A, 'goal', '01934f5e-0000-7000-8000-0000000000a2')".into()),
        ("23503", "UPDATE purpose SET target_minor = 1, target_currency = 'USD' WHERE user_id = $A".into()),
        // The same file twice, and one identity document for two people.
        ("23505", "INSERT INTO document (user_id, kind, object_key, content_hmac, byte_size) VALUES ($A, 'e_invoice', 'documents/other', sha256('statement'), 1)".into()),
        ("23514", "INSERT INTO document (user_id, kind, object_key, content_hmac, byte_size) VALUES ($A, 'e_invoice', 'documents/other', 'short', 1)".into()),
        ("23514", "UPDATE person SET nit_last_two = '7' WHERE user_id = $A".into()),
        ("23514", "UPDATE finding SET status = 'confirmed' WHERE user_id = $A".into()),
        ("23514", "UPDATE payment SET status = 'approved' WHERE user_id = $A".into()),
        ("23514", "UPDATE refund SET status = 'executed' WHERE user_id = $A".into()),
        ("23514", "UPDATE referral SET status = 'credited' WHERE user_id = $A".into()),
        ("23514", "INSERT INTO obligation (user_id, kind, period, due_on) VALUES ($A, 'vat', 'empty', '2026-03-01')".into()),
        ("23514", "INSERT INTO receivable (user_id, business_id, contract_id, amount_minor, currency, issued_on) VALUES ($A, '01934f5e-0000-7000-8000-0000000000a1', '01934f5e-0000-7000-8000-0000000000a3', 1, 'COP', '2026-01-01')".into()),
        ("23514", "UPDATE purpose SET target_minor = 1 WHERE user_id = $A".into()),
        ("23P01", "INSERT INTO pass (user_id, plan, valid_during) VALUES ($A, 'annual', '[2026-01-15 00:00-05,2027-01-15 00:00-05)')".into()),
        ("23505", "INSERT INTO payment (user_id, pass_id, gateway, gateway_reference, amount_minor, currency) VALUES ($A, '01934f5e-0000-7000-8000-0000000000a9', 'gateway', 'ref-1', 1, 'COP')".into()),
        ("23514", "INSERT INTO referral (user_id, referred_user_id, code) VALUES ($A, $A, 'ANA')".into()),
        ("23505", "INSERT INTO referral (user_id, referred_user_id, code) VALUES ($A, $B, 'ANA')".into()),
        // Only what can change may be updated, and services delete nothing.
        ("42501", "UPDATE account SET currency = 'USD' WHERE user_id = $A".into()),
        ("42501", "UPDATE payment SET amount_minor = 2 WHERE user_id = $A".into()),
        ("23514", "INSERT INTO person_key (user_id, sealed) VALUES ($A, sha256('in clear'))".into()),
        ("42501", "UPDATE person_key SET sealed = 'other' WHERE user_id = $A".into()),
        ("42501", "DELETE FROM document".into()),
        ("42501", "INSERT INTO currency (code, minor_unit_exponent, name) VALUES ('EUR', 2, 'Euro')".into()),
    ];
    for (expected, sql) in cases {
        let sql = sql
            .replace("$A", &format!("'{ANA}'"))
            .replace("$B", &format!("'{BETO}'"));
        let mut tx = api.begin().await.expect("begin");
        act_as(&mut tx, ANA).await;
        let error = sqlx::query(AssertSqlSafe(sql.clone()))
            .execute(&mut *tx)
            .await
            .expect_err(&sql);
        assert_eq!(sqlstate(&error), expected, "{sql}\n{error}");
    }

    let mut tx = api.begin().await.expect("begin");
    act_as(&mut tx, BETO).await;
    let error =
        sqlx::query("UPDATE person SET document_type = 'cc', document_number_hmac = sha256('ana')")
            .execute(&mut *tx)
            .await
            .expect_err("one person per identity document");
    assert_eq!(sqlstate(&error), "23505");
    tx.rollback().await.expect("rollback");

    let mut tx = api.begin().await.expect("begin");
    act_as(&mut tx, BETO).await;
    sqlx::query("UPDATE person SET document_type = 'ce', document_number_hmac = sha256('ana')")
        .execute(&mut *tx)
        .await
        .expect("a foreigner's card may carry the same number");
}

/// Without a row in a table, the tests below would prove nothing about it.
/// `schema-compat.sh` skips this one: a seed cannot know tables added later.
#[tokio::test]
async fn the_seed_covers_every_table() {
    let (_container, admin, api) = seeded().await;
    let mut tx = api.begin().await.expect("begin");
    act_as(&mut tx, ANA).await;
    for table in user_tables(&admin).await {
        let own: i64 = sqlx::query_scalar(AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
            .fetch_one(&mut *tx)
            .await
            .expect("count");
        assert!(own > 0, "{table}: the seed gives Ana a row");
    }
}

#[tokio::test]
async fn users_never_see_or_touch_each_others_rows() {
    let (_container, admin, api) = seeded().await;

    let unprotected: Vec<String> = sqlx::query_scalar(
        "SELECT relname::text FROM pg_class \
         WHERE relname = ANY($1) AND NOT (relrowsecurity AND relforcerowsecurity)",
    )
    .bind(user_tables(&admin).await)
    .fetch_all(&admin)
    .await
    .expect("inspect");
    assert_eq!(unprotected, Vec::<String>::new());

    for table in user_tables(&admin).await {
        let count = || AssertSqlSafe(format!("SELECT count(*) FROM {table}"));
        let mut tx = api.begin().await.expect("begin");
        act_as(&mut tx, "01934f5e-0000-7000-8000-00000000000c").await;
        let others: i64 = sqlx::query_scalar(count())
            .fetch_one(&mut *tx)
            .await
            .expect("count");
        assert_eq!(others, 0, "{table}");
        tx.commit().await.expect("commit");

        // Forgetting the user is an error, never an empty answer: on a new
        // connection, and on one whose last transaction had a user.
        let fresh = pool_as(&admin, "app_api", 1).await;
        for (pool, expected) in [(&fresh, "42704"), (&api, "22P02")] {
            let error = sqlx::query(count())
                .execute(pool)
                .await
                .expect_err("no user");
            assert_eq!(sqlstate(&error), expected, "{table}: {error}");
        }
        fresh.close().await;
    }

    let mut tx = api.begin().await.expect("begin");
    act_as(&mut tx, ANA).await;
    let updated =
        sqlx::query("UPDATE business SET archived_on = '2026-12-01' WHERE user_id = $1::uuid")
            .bind(BETO)
            .execute(&mut *tx)
            .await
            .expect("sees nothing to update");
    assert_eq!(updated.rows_affected(), 0);
    let error = sqlx::query("INSERT INTO business (user_id, kind) VALUES ($1::uuid, 'retail')")
        .bind(BETO)
        .execute(&mut *tx)
        .await
        .expect_err("cannot write for Beto");
    assert_eq!(sqlstate(&error), "42501");
}

#[tokio::test]
async fn erasing_a_person_leaves_no_row_behind() {
    let (_container, admin, _api) = seeded().await;
    let erasure = pool_as(&admin, "erasure", 1).await;

    let mut tx = erasure.begin().await.expect("begin");
    act_as(&mut tx, ANA).await;
    let erased = sqlx::query("DELETE FROM person")
        .execute(&mut *tx)
        .await
        .expect("erase");
    assert_eq!(erased.rows_affected(), 1);
    tx.commit().await.expect("commit");

    for table in user_tables(&admin).await {
        let left: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT count(*) FROM {table} WHERE user_id = '{ANA}'"
        )))
        .fetch_one(&admin)
        .await
        .expect("count");
        assert_eq!(left, 0, "{table}");
    }
    let businesses: i64 = sqlx::query_scalar("SELECT count(*) FROM business")
        .fetch_one(&admin)
        .await
        .expect("count");
    assert_eq!(businesses, 1, "Beto keeps his");
}

#[tokio::test]
async fn money_is_never_stored_as_a_fraction() {
    let (_container, admin) = database(1).await;
    let fractional: Vec<String> = sqlx::query_scalar(
        "SELECT table_name || '.' || column_name FROM information_schema.columns \
         WHERE table_schema = 'public' AND data_type IN ('real', 'double precision', 'numeric', 'money')",
    )
    .fetch_all(&admin)
    .await
    .expect("inspect");
    assert_eq!(fractional, Vec::<String>::new());

    let exponents: Vec<(String, i16)> =
        sqlx::query_as("SELECT code, minor_unit_exponent FROM currency ORDER BY code")
            .fetch_all(&admin)
            .await
            .expect("currencies");
    for (code, exponent) in exponents {
        let currency: common::Currency = code.parse().expect("known to the product");
        assert_eq!(i16::from(currency.minor_unit_exponent()), exponent);
    }
}

#[tokio::test]
async fn the_database_accepts_exactly_the_domains_values() {
    let (_container, admin, api) = seeded().await;

    let mut tx = api.begin().await.expect("begin");
    act_as(&mut tx, ANA).await;
    for subtype in AccountSubtype::ALL {
        let kind: String = sqlx::query_scalar(
            "INSERT INTO account (user_id, subtype, currency, opened_on) \
             VALUES ($1::uuid, $2, 'USD', '2026-01-01') RETURNING kind",
        )
        .bind(ANA)
        .bind(subtype.as_str())
        .fetch_one(&mut *tx)
        .await
        .expect("a known subtype");
        assert_eq!(kind, subtype.kind().as_str(), "{subtype:?}");
    }
    tx.rollback().await.expect("rollback");

    let kinds = AccountKind::ALL.iter().map(|kind| kind.as_str());
    let listed = [
        (
            "SELECT pg_get_expr(adbin, adrelid) FROM pg_attrdef \
             JOIN pg_attribute ON attrelid = adrelid AND attnum = adnum \
             WHERE adrelid = 'account'::regclass AND attname = 'kind'",
            AccountSubtype::ALL
                .iter()
                .map(|subtype| subtype.as_str())
                .chain(kinds)
                .collect::<BTreeSet<_>>(),
        ),
        (
            "SELECT pg_get_constraintdef(oid) FROM pg_constraint WHERE conname = 'business_kind_check'",
            BusinessKind::ALL.iter().map(|kind| kind.as_str()).collect(),
        ),
        (
            "SELECT pg_get_constraintdef(oid) FROM pg_constraint WHERE conname = 'source_reading_source_check'",
            SourceKind::ALL.iter().map(|kind| kind.as_str()).collect(),
        ),
        (
            "SELECT pg_get_constraintdef(oid) FROM pg_constraint WHERE conname = 'source_reading_extractor_kind_check'",
            ExtractorKind::ALL
                .iter()
                .map(|kind| kind.as_str())
                .collect(),
        ),
        (
            "SELECT pg_get_constraintdef(oid) FROM pg_constraint WHERE conname = 'contract_status_check'",
            ContractStatus::ALL
                .iter()
                .map(|status| status.as_str())
                .collect(),
        ),
        (
            "SELECT pg_get_constraintdef(oid) FROM pg_constraint WHERE conname = 'contract_term_withholding_profile_check'",
            WithholdingProfile::ALL
                .iter()
                .map(|profile| profile.as_str())
                .collect(),
        ),
        (
            "SELECT pg_get_constraintdef(oid) FROM pg_constraint WHERE conname = 'ledger_transaction_kind_check'",
            TransactionKind::ALL
                .iter()
                .map(|kind| kind.as_str())
                .collect(),
        ),
    ];
    for (definition, domain) in listed {
        let definition: String = sqlx::query_scalar(definition)
            .fetch_one(&admin)
            .await
            .expect("the list of values");
        // Every other piece between quotes is a value.
        let stored: BTreeSet<&str> = definition.split('\'').skip(1).step_by(2).collect();
        assert_eq!(stored, domain);
    }
}
