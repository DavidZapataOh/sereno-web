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

/// Every rate saved, with who said so and in which answer.
async fn proofs(admin: &PgPool) -> Vec<(Date, String, String)> {
    sqlx::query_as(
        "SELECT s.day, r.source, r.body FROM exchange_rate_source s \
         JOIN rate_response r ON r.id = s.response_id ORDER BY 1, 2",
    )
    .fetch_all(admin)
    .await
    .expect("proofs")
}

async fn answers(admin: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM rate_response")
        .fetch_one(admin)
        .await
        .expect("count")
}

const SATURDAY: Date = date!(2026 - 11 - 14);
const SUNDAY: Date = date!(2026 - 11 - 15);
const MONDAY: Date = date!(2026 - 11 - 16);

#[tokio::test]
async fn each_source_vouches_once_whenever_it_answers() {
    let (_container, admin, worker, api) = stores().await;
    let weekend = [dollar(SATURDAY, "3316.7"), dollar(SUNDAY, "3316.7")];
    let certified = RateResponse {
        body: "<value>3316.7</value>".into(),
        ..answer(RateSource::Superfinanciera)
    };
    let open_data = answer(RateSource::DatosAbiertos);
    let proof = |day, response: &RateResponse| {
        (
            day,
            response.source.as_str().to_owned(),
            response.body.clone(),
        )
    };
    let save = async |rates: &[Rate], response: &RateResponse| {
        worker
            .record_official_rates(rates, response)
            .await
            .expect("save")
    };

    assert_eq!(save(&weekend, &certified).await, 2);
    // Later, the other source confirms one day.
    assert_eq!(save(&weekend[..1], &open_data).await, 1);
    let expected = [
        proof(SATURDAY, &open_data),
        proof(SATURDAY, &certified),
        proof(SUNDAY, &certified),
    ];
    assert_eq!(proofs(&admin).await, expected);

    // Repeating itself adds nothing, even twice in one answer.
    assert_eq!(save(&[weekend[1], weekend[1]], &certified).await, 0);
    assert_eq!(answers(&admin).await, 2);

    let read = async |base, quote, day| api.official_rate(base, quote, day).await.expect("read");
    assert_eq!(read(USD, COP, SUNDAY).await, Some(weekend[1]));
    assert_eq!(read(USD, COP, MONDAY).await, None, "never the day before's");
    assert_eq!(read(COP, USD, SUNDAY).await, None);
}

#[tokio::test]
async fn another_value_for_a_day_saves_nothing() {
    let (_container, admin, worker, _api) = stores().await;
    let saved = dollar(SUNDAY, "3316.7");
    let open_data = answer(RateSource::DatosAbiertos);
    worker
        .record_official_rates(&[saved], &open_data)
        .await
        .expect("save");
    let before = proofs(&admin).await;
    for (rates, day, first, second) in [
        (
            [dollar(MONDAY, "3400"), dollar(SUNDAY, "3316.71")],
            SUNDAY,
            "3316.7",
            "3316.71",
        ),
        (
            [dollar(MONDAY, "3400"), dollar(MONDAY, "3401")],
            MONDAY,
            "3400",
            "3401",
        ),
    ] {
        let error = worker
            .record_official_rates(&rates, &answer(RateSource::Superfinanciera))
            .await
            .expect_err("conflict");
        assert_eq!(
            error.to_string(),
            format!("two official rates for {day}: {first} and {second}")
        );
        assert_eq!(proofs(&admin).await, before);
        assert_eq!(answers(&admin).await, 1);
    }
}

#[tokio::test]
async fn loads_at_once_save_one_value() {
    let (_container, admin, worker, _api) = stores().await;
    let open_data = answer(RateSource::DatosAbiertos);
    let save = async |rates: [Rate; 2]| worker.record_official_rates(&rates, &open_data).await;
    let weekend = [dollar(SATURDAY, "3316.7"), dollar(SUNDAY, "3316.7")];
    let (one, two) = tokio::join!(save(weekend), save([weekend[1], weekend[0]]));
    assert_eq!(one.expect("save") + two.expect("save"), 2);
    assert_eq!(answers(&admin).await, 1);

    let monday = |value| [dollar(MONDAY, value), weekend[0]];
    let (one, two) = tokio::join!(save(monday("3400")), save(monday("3401")));
    assert!(
        matches!(
            (&one, &two),
            (Ok(1), Err(StoreError::RateConflict { .. }))
                | (Err(StoreError::RateConflict { .. }), Ok(1))
        ),
        "{one:?} {two:?}"
    );
}

#[tokio::test]
async fn only_the_worker_writes_rates_and_nobody_changes_them() {
    let (_container, admin, worker, api) = stores().await;
    let rates = [dollar(SATURDAY, "3316.7")];
    let answer = answer(RateSource::Superfinanciera);
    let error = api
        .record_official_rates(&rates, &answer)
        .await
        .expect_err("the API only reads");
    assert!(
        matches!(&error, StoreError::Rejected { sqlstate, .. } if sqlstate == "42501"),
        "{error:?}"
    );
    worker
        .record_official_rates(&rates, &answer)
        .await
        .expect("save");
    for statement in [
        "UPDATE exchange_rate SET value_e8 = 1",
        "DELETE FROM exchange_rate",
        "TRUNCATE exchange_rate CASCADE",
        "UPDATE exchange_rate_source SET day = day + 1",
        "DELETE FROM exchange_rate_source",
        "TRUNCATE exchange_rate_source",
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
