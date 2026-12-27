//! What row-level security costs a read: the same query as `app_api`, held to
//! the policy, and as a superuser, who is not. 100,000 synthetic people with
//! four accounts each.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use sqlx::{PgPool, Row as _};
use store::testing::{database, pool_as};

const PEOPLE: &str = "\
INSERT INTO person (user_id)
SELECT overlay(md5(n::text) placing '7' from 13 for 1)::uuid FROM generate_series(1, 100000) n;
INSERT INTO account (user_id, subtype, currency, opened_on)
SELECT user_id, subtype, 'COP', '2026-01-01'
FROM person, unnest(ARRAY['bank_deposit', 'cash', 'credit_card', 'usd_wallet']) subtype;
VACUUM ANALYZE person;
VACUUM ANALYZE account;";

async fn read_accounts(pool: &PgPool, user: &str) -> usize {
    let mut tx = pool.begin().await.expect("begin");
    sqlx::query("SELECT set_config('app.user_id', $1, true)")
        .bind(user)
        .execute(&mut *tx)
        .await
        .expect("set the user");
    let rows = sqlx::query(
        "SELECT id, subtype, currency, opened_on FROM account WHERE user_id = $1::uuid ORDER BY id",
    )
    .bind(user)
    .fetch_all(&mut *tx)
    .await
    .expect("read");
    tx.commit().await.expect("commit");
    rows.len()
}

fn row_security(c: &mut Criterion) {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let (_container, admin, api, user) = runtime.block_on(async {
        let (container, admin) = database(1).await;
        for statement in PEOPLE.split_inclusive(';') {
            sqlx::raw_sql(statement)
                .execute(&admin)
                .await
                .expect("load");
        }
        let user: String = sqlx::query("SELECT user_id::text FROM person OFFSET 50000 LIMIT 1")
            .fetch_one(&admin)
            .await
            .expect("a person")
            .get(0);
        let api = pool_as(&admin, "app_api", 1).await;
        (container, admin, api, user)
    });

    let mut group = c.benchmark_group("read_accounts");
    for (name, pool) in [("without_policy", &admin), ("with_policy", &api)] {
        group.bench_function(name, |b| {
            b.to_async(&runtime).iter(|| async {
                assert_eq!(black_box(read_accounts(pool, &user).await), 4);
            });
        });
    }
    group.finish();
}

criterion_group!(benches, row_security);
criterion_main!(benches);
