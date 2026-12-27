//! Official exchange rates: saved once, with their proof.
//! Postgres runs in a container (`store::testing`): needs a Docker daemon.

use common::Currency::{COP, USD};
use ledger::{Rate, RateSource};
use sqlx::{PgPool, error::DatabaseError};
use store::{
    RateResponse, Store, StoreError,
    testing::{Container, database, pool_as},
};
use time::{
    Date,
    macros::{date, datetime},
};

fn dollar(day: Date, value: &str) -> Rate {
    Rate {
        base: USD,
        quote: COP,
        day,
        value: value.parse().expect("a rate"),
    }
}

fn answer(source: RateSource) -> RateResponse {
    RateResponse {
        source,
        url: "https://www.datos.gov.co/resource/32sa-8pi3.json".into(),
        body: r#"[{"valor":"3316.7"}]"#.into(),
        fetched_at: datetime!(2026-11-14 00:00 UTC),
    }
}

async fn stores() -> (Container, PgPool, Store, Store) {
    let (container, admin) = database(1).await;
    let worker = Store::new(pool_as(&admin, "app_worker", 4).await);
    let api = Store::new(pool_as(&admin, "app_api", 1).await);
    (container, admin, worker, api)
}

async fn responses(admin: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM rate_response")
        .fetch_one(admin)
        .await
        .expect("count")
}

#[tokio::test]
async fn a_rate_is_saved_once_with_its_proof() {
    let (_container, admin, worker, api) = stores().await;
    let weekend = [
        dollar(date!(2026 - 11 - 14), "3316.7"),
        dollar(date!(2026 - 11 - 15), "3316.7"),
    ];
    let (open_data, bank) = (
        answer(RateSource::DatosAbiertos),
        answer(RateSource::Superfinanciera),
    );
    let save = async |rates: &[Rate]| {
        worker
            .record_official_rates(rates, &open_data, Some(&bank))
            .await
    };
    assert_eq!(save(&weekend).await.expect("save"), 2);
    let read = async |day| api.official_rate(USD, COP, day).await.expect("read");
    assert_eq!(read(date!(2026 - 11 - 15)).await, Some(weekend[1]));
    assert_eq!(
        read(date!(2026 - 11 - 16)).await,
        None,
        "never the day before's"
    );
    assert_eq!(
        api.official_rate(COP, USD, date!(2026 - 11 - 15))
            .await
            .expect("read"),
        None
    );

    // Again, and with a new day: only that one is added.
    assert_eq!(save(&weekend).await.expect("save"), 0);
    assert_eq!(responses(&admin).await, 2);
    let monday = dollar(date!(2026 - 11 - 16), "3316.7");
    assert_eq!(save(&[weekend[1], monday]).await.expect("save"), 1);

    // Another value for a saved day saves nothing, not even the new day.
    let tuesday = dollar(date!(2026 - 11 - 17), "3400");
    let error = save(&[dollar(date!(2026 - 11 - 15), "3316.71"), tuesday])
        .await
        .expect_err("conflict");
    assert!(
        matches!(error, StoreError::RateConflict { day } if day == date!(2026 - 11 - 15)),
        "{error:?}"
    );
    assert_eq!(read(tuesday.day).await, None);
    assert_eq!(read(weekend[1].day).await, Some(weekend[1]));
    assert_eq!(responses(&admin).await, 4);
}

#[tokio::test]
async fn two_loads_at_once_save_a_rate_once() {
    let (_container, admin, worker, _api) = stores().await;
    let rates = [dollar(date!(2026 - 11 - 14), "3316.7")];
    let answer = answer(RateSource::DatosAbiertos);
    let save = || worker.record_official_rates(&rates, &answer, None);
    let (one, two) = tokio::join!(save(), save());
    assert_eq!(one.expect("save") + two.expect("save"), 1);
    assert_eq!(responses(&admin).await, 1);
}

#[tokio::test]
async fn only_the_worker_writes_rates_and_nobody_changes_them() {
    let (_container, admin, worker, api) = stores().await;
    let rates = [dollar(date!(2026 - 11 - 14), "3316.7")];
    let answer = answer(RateSource::Superfinanciera);
    let error = api
        .record_official_rates(&rates, &answer, None)
        .await
        .expect_err("the API only reads");
    assert!(
        matches!(&error, StoreError::Rejected { sqlstate, .. } if sqlstate == "42501"),
        "{error:?}"
    );
    worker
        .record_official_rates(&rates, &answer, None)
        .await
        .expect("save");
    for statement in [
        "UPDATE exchange_rate SET value_e8 = 1",
        "DELETE FROM exchange_rate",
        "TRUNCATE exchange_rate",
        "UPDATE rate_response SET body = ''",
        "DELETE FROM rate_response",
        "TRUNCATE rate_response CASCADE",
    ] {
        let error = sqlx::query(statement)
            .execute(&admin)
            .await
            .expect_err(statement);
        let code = error.as_database_error().and_then(DatabaseError::code);
        assert_eq!(code.as_deref(), Some("23001"), "{statement}: {error}");
    }
}
