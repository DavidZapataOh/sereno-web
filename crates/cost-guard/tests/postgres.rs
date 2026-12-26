//! Postgres runs in a container (`store::testing`): needs a Docker daemon.

use std::{
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
    time::{Duration, Instant},
};

use common::UserId;
use cost_guard::{
    Budget, Budgets, CostGuard, CostGuardError, CostKind, Limit, ModelId, Priority,
    TemplateCategory, budget_day,
};
use jiff::Timestamp;
use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData, ScopeMetrics};
use sqlx::PgPool;
use store::testing::database;
use telemetry::{Environment, TelemetryConfig, TestTelemetry};
use uuid::Uuid;

const POOL_SIZE: u32 = 20;

const AI: CostKind = CostKind::AiTokens {
    model: ModelId("claude-haiku"),
};
const WHATSAPP: CostKind = CostKind::WhatsAppBusinessInitiated {
    category: TemplateCategory::Utility,
};

#[expect(clippy::unwrap_used, reason = "fixture built from constants")]
fn config() -> TelemetryConfig {
    TelemetryConfig {
        service_name: "worker",
        service_version: "1.2.3",
        environment: Environment::Local,
        otlp_endpoint: "http://127.0.0.1:4317".parse().unwrap(),
        sentry_dsn: None,
    }
}

fn user(n: u128) -> UserId {
    UserId::new(Uuid::from_u128(n))
}

fn ai_budget(soft: u64, hard: u64) -> Budgets {
    Budgets {
        ai_micro_usd: Budget { soft, hard },
        ..Budgets::INITIAL
    }
}

async fn counter(pool: &PgPool, user: UserId, kind: &str, day: &str) -> Option<i64> {
    sqlx::query_scalar(
        "SELECT units FROM cost_counter WHERE user_id = $1 AND kind = $2 AND day = $3::date",
    )
    .bind(user.as_uuid())
    .bind(kind)
    .bind(day)
    .fetch_optional(pool)
    .await
    .expect("read counter")
}

/// One exported data point of a counter on the `sereno` meter.
#[derive(Debug, PartialEq)]
struct Point {
    metric: String,
    attrs: Vec<(String, String)>,
    value: f64,
}

/// Every counter data point of the latest export from the `sereno` meter.
fn points(t: &TestTelemetry) -> Vec<Point> {
    t.flush();
    let mut exports = t.metrics.get_finished_metrics().expect("read exports");
    let latest = exports.pop().expect("at least one export");
    let mut points = Vec::new();
    for metric in latest
        .scope_metrics()
        .filter(|scope| scope.scope().name() == "sereno")
        .flat_map(ScopeMetrics::metrics)
    {
        let mut push = |attrs: Vec<(String, String)>, value: f64| {
            let mut attrs = attrs;
            attrs.sort();
            points.push(Point {
                metric: metric.name().to_owned(),
                attrs,
                value,
            });
        };
        match metric.data() {
            AggregatedMetrics::U64(MetricData::Sum(sum)) => {
                for p in sum.data_points() {
                    #[expect(clippy::cast_precision_loss, reason = "small test counts")]
                    push(attrs(p.attributes()), p.value() as f64);
                }
            }
            AggregatedMetrics::F64(MetricData::Sum(sum)) => {
                for p in sum.data_points() {
                    push(attrs(p.attributes()), p.value());
                }
            }
            _ => panic!("{} is not a counter", metric.name()),
        }
    }
    points.sort_by(|a, b| (&a.metric, &a.attrs).cmp(&(&b.metric, &b.attrs)));
    points
}

fn attrs<'a>(kvs: impl Iterator<Item = &'a opentelemetry::KeyValue>) -> Vec<(String, String)> {
    kvs.map(|kv| (kv.key.to_string(), kv.value.to_string()))
        .collect()
}

fn point(metric: &str, attrs: &[(&str, &str)], value: f64) -> Point {
    Point {
        metric: metric.to_owned(),
        attrs: attrs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        value,
    }
}

fn value(t: &TestTelemetry, metric: &str, attrs: &[(&str, &str)]) -> Option<f64> {
    let wanted = point(metric, attrs, 0.0);
    points(t)
        .into_iter()
        .find(|p| p.metric == wanted.metric && p.attrs == wanted.attrs)
        .map(|p| p.value)
}

/// Waits for the override metric, recorded off the request path.
async fn overrides_reach(t: &TestTelemetry, expected: f64) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while value(t, "cost_guard_override", &[("reason", "deadline")]) != Some(expected) {
        assert!(
            Instant::now() < deadline,
            "override never reached {expected}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn today() -> String {
    budget_day(Timestamp::now()).date.to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn ten_thousand_concurrent_calls_stop_exactly_at_hard() {
    let t = telemetry::init_for_test(config());
    let (_container, pool) = database(POOL_SIZE).await;
    // Opening connections counts against the guard's time to answer.
    let mut open = Vec::new();
    for _ in 0..POOL_SIZE {
        open.push(pool.acquire().await.expect("connect"));
    }
    drop(open);
    let guard = Arc::new(CostGuard::new(pool.clone(), ai_budget(100, 200)));

    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..100 {
        let guard = Arc::clone(&guard);
        tasks.spawn(async move {
            let mut ok = 0_u32;
            for _ in 0..100 {
                match guard.reserve(user(1), AI, 1, Priority::Essential).await {
                    Ok(_) => ok += 1,
                    Err(CostGuardError::Exceeded { limit: Limit::Hard }) => {}
                    Err(other) => panic!("unexpected {other}"),
                }
            }
            ok
        });
    }
    let ok_count: u32 = tasks.join_all().await.into_iter().sum();

    assert_eq!(ok_count, 200);
    assert_eq!(counter(&pool, user(1), "ai", &today()).await, Some(200));
    assert_eq!(
        value(
            &t,
            "cost_guard_blocked",
            &[("kind", "ai"), ("limit", "hard")]
        ),
        Some(9_800.0)
    );
}

#[tokio::test]
async fn optional_stops_at_soft_and_essential_continues() {
    let t = telemetry::init_for_test(config());
    let (_container, pool) = database(POOL_SIZE).await;
    let guard = CostGuard::new(pool.clone(), ai_budget(5, 10));

    for _ in 0..5 {
        let _ = guard
            .reserve(user(1), AI, 1, Priority::Optional)
            .await
            .expect("under soft");
    }
    assert!(matches!(
        guard.reserve(user(1), AI, 1, Priority::Optional).await,
        Err(CostGuardError::Exceeded { limit: Limit::Soft })
    ));
    for _ in 0..5 {
        let _ = guard
            .reserve(user(1), AI, 1, Priority::Essential)
            .await
            .expect("under hard");
    }
    assert!(matches!(
        guard.reserve(user(1), AI, 1, Priority::Essential).await,
        Err(CostGuardError::Exceeded { limit: Limit::Hard })
    ));

    assert_eq!(counter(&pool, user(1), "ai", &today()).await, Some(10));
    assert_eq!(
        value(
            &t,
            "cost_guard_blocked",
            &[("kind", "ai"), ("limit", "soft")]
        ),
        Some(1.0)
    );
    assert_eq!(
        value(
            &t,
            "cost_guard_blocked",
            &[("kind", "ai"), ("limit", "hard")]
        ),
        Some(1.0)
    );
}

#[tokio::test]
async fn a_request_larger_than_the_limit_is_denied_and_not_counted() {
    let _t = telemetry::init_for_test(config());
    let (_container, pool) = database(POOL_SIZE).await;
    let guard = CostGuard::new(pool.clone(), ai_budget(5, 10));

    assert!(matches!(
        guard.reserve(user(1), AI, 11, Priority::Essential).await,
        Err(CostGuardError::Exceeded { limit: Limit::Hard })
    ));
    assert_eq!(counter(&pool, user(1), "ai", &today()).await, None);
}

#[tokio::test]
async fn overflow_denies_instead_of_failing() {
    let _t = telemetry::init_for_test(config());
    let (_container, pool) = database(POOL_SIZE).await;
    let guard = CostGuard::new(pool.clone(), ai_budget(u64::MAX, u64::MAX));
    let max = i64::MAX.cast_unsigned();

    let _ = guard
        .reserve(user(1), AI, max, Priority::Essential)
        .await
        .expect("the largest storable amount fits");
    assert!(matches!(
        guard.reserve(user(1), AI, 1, Priority::Essential).await,
        Err(CostGuardError::Exceeded { limit: Limit::Hard })
    ));
    assert!(matches!(
        guard
            .reserve(user(2), AI, max + 1, Priority::Essential)
            .await,
        Err(CostGuardError::Exceeded { limit: Limit::Hard })
    ));
    assert_eq!(
        counter(&pool, user(1), "ai", &today()).await,
        Some(i64::MAX)
    );
}

#[tokio::test]
async fn deadline_alert_passes_over_hard_and_records_override() {
    let t = telemetry::init_for_test(config());
    let (_container, pool) = database(POOL_SIZE).await;
    let guard = CostGuard::new(pool.clone(), ai_budget(5, 10));

    let _ = guard
        .reserve(user(1), AI, 10, Priority::Essential)
        .await
        .expect("exactly at hard");
    // Under the limit: allowed without an override.
    let _ = guard
        .reserve(user(2), AI, 1, Priority::DeadlineAlert)
        .await
        .expect("deadline alert");
    let alert = guard
        .reserve(user(1), AI, 1, Priority::DeadlineAlert)
        .await
        .expect("deadline alerts are never blocked");
    guard.settle(alert, 1).await.expect("settle");

    overrides_reach(&t, 1.0).await;
    // Both reads are done well within this; a second override would show.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        value(&t, "cost_guard_override", &[("reason", "deadline")]),
        Some(1.0)
    );
    assert_eq!(counter(&pool, user(1), "ai", &today()).await, Some(10));
    assert_eq!(counter(&pool, user(2), "ai", &today()).await, None);
}

#[tokio::test]
async fn counters_live_in_the_bogota_day_partition() {
    let _t = telemetry::init_for_test(config());
    let (_container, pool) = database(POOL_SIZE).await;
    let guard = CostGuard::new(pool.clone(), Budgets::INITIAL);

    let _ = guard
        .reserve(user(1), WHATSAPP, 1, Priority::Essential)
        .await
        .expect("reserve");

    let day = budget_day(Timestamp::now()).date;
    let (stored_day, partition, bounds): (String, String, String) = sqlx::query_as(
        "SELECT c.day::text, p.relname::text, pg_get_expr(p.relpartbound, p.oid) \
         FROM cost_counter c JOIN pg_class p ON p.oid = c.tableoid WHERE c.user_id = $1",
    )
    .bind(user(1).as_uuid())
    .fetch_one(&pool)
    .await
    .expect("one row");
    assert_eq!(stored_day, day.to_string());
    assert_eq!(
        partition,
        format!("cost_counter_p{}", day.strftime("%Y%m%d"))
    );
    assert_eq!(
        bounds,
        format!(
            "FOR VALUES FROM ('{day}') TO ('{}')",
            day.tomorrow().expect("in range")
        )
    );
}

static NOW: AtomicI64 = AtomicI64::new(0);

fn test_clock() -> Timestamp {
    Timestamp::from_second(NOW.load(Ordering::SeqCst)).expect("in range")
}

fn set_now(text: &str) {
    let ts: Timestamp = text.parse().expect("RFC 3339");
    NOW.store(ts.as_second(), Ordering::SeqCst);
}

#[tokio::test]
async fn settle_after_midnight_adjusts_reservation_day() {
    let _t = telemetry::init_for_test(config());
    let (_container, pool) = database(POOL_SIZE).await;
    let guard = CostGuard::new(pool.clone(), Budgets::INITIAL).with_clock(test_clock);

    set_now("2027-01-01T04:59:59Z");
    let reservation = guard
        .reserve(user(1), AI, 100, Priority::Essential)
        .await
        .expect("reserve");
    set_now("2027-01-01T05:00:01Z");
    guard.settle(reservation, 40).await.expect("settle");

    assert_eq!(counter(&pool, user(1), "ai", "2026-12-31").await, Some(40));
    assert_eq!(counter(&pool, user(1), "ai", "2027-01-01").await, None);
}

#[tokio::test]
async fn settle_releases_an_unused_reservation() {
    let _t = telemetry::init_for_test(config());
    let (_container, pool) = database(POOL_SIZE).await;
    let guard = CostGuard::new(pool.clone(), ai_budget(5, 10));

    let failed_call = guard
        .reserve(user(1), AI, 10, Priority::Essential)
        .await
        .expect("reserve");
    guard.settle(failed_call, 0).await.expect("settle");

    assert_eq!(counter(&pool, user(1), "ai", &today()).await, Some(0));
    let _ = guard
        .reserve(user(1), AI, 10, Priority::Essential)
        .await
        .expect("the released units are available again");
}

/// The pool waits up to 5 s for a connection; the guard must not (250 ms timeout).
#[tokio::test]
async fn database_down_fails_closed_except_deadline_alerts() {
    let t = telemetry::init_for_test(config());
    let (container, pool) = database(POOL_SIZE).await;
    let guard = CostGuard::new(pool, Budgets::INITIAL);
    let held = guard
        .reserve(user(2), AI, 10, Priority::Essential)
        .await
        .expect("reserve while up");
    container
        .stop_with_timeout(Some(0))
        .await
        .expect("stop postgres");

    let started = Instant::now();
    let optional = guard.reserve(user(1), AI, 1, Priority::Optional).await;
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    assert!(matches!(optional, Err(CostGuardError::Unavailable(_))));

    let started = Instant::now();
    let essential = guard
        .reserve(user(1), WHATSAPP, 1, Priority::Essential)
        .await;
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    assert!(matches!(essential, Err(CostGuardError::Unavailable(_))));

    let started = Instant::now();
    let settled = guard.settle(held, 4).await;
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    assert!(matches!(settled, Err(CostGuardError::Unavailable(_))));

    let started = Instant::now();
    let alert = guard
        .reserve(user(1), WHATSAPP, 1, Priority::DeadlineAlert)
        .await
        .expect("deadline alerts pass with the database down");
    assert!(
        started.elapsed() < Duration::from_millis(250),
        "{:?}",
        started.elapsed()
    );
    guard
        .settle(alert, 1)
        .await
        .expect("settling a deadline alert never touches the database");

    assert_eq!(
        value(
            &t,
            "cost_guard_blocked",
            &[("kind", "ai"), ("limit", "unavailable")]
        ),
        Some(1.0)
    );
    assert_eq!(
        value(
            &t,
            "cost_guard_blocked",
            &[("kind", "whatsapp"), ("limit", "unavailable")]
        ),
        Some(1.0)
    );
}

#[tokio::test]
async fn unavailable_error_debug_hides_the_database_message() {
    let (_container, pool) = database(1).await;
    let err = sqlx::query("SELECT 'secret-value'::int")
        .execute(&pool)
        .await
        .expect_err("not an integer");
    assert!(
        format!("{err:?}").contains("secret-value"),
        "fixture: {err:?}"
    );

    let debug = format!("{:?}", CostGuardError::Unavailable(err));

    assert_eq!(
        debug,
        "Unavailable(SafeDbError { kind: Database, sqlstate: Some(\"22P02\"), constraint: None })"
    );
}

#[tokio::test]
async fn metrics_have_no_user_labels() {
    let t = telemetry::init_for_test(config());
    let (_container, pool) = database(POOL_SIZE).await;
    let guard = CostGuard::new(
        pool,
        Budgets {
            ai_micro_usd: Budget {
                soft: 50,
                hard: 100,
            },
            whatsapp_messages: Budget { soft: 1, hard: 1 },
        },
    );

    let ai = guard
        .reserve(user(7), AI, 50, Priority::Optional)
        .await
        .expect("reserve ai");
    guard.settle(ai, 40).await.expect("settle ai");
    let _ = guard.reserve(user(7), AI, 11, Priority::Optional).await;
    let wa = guard
        .reserve(user(7), WHATSAPP, 1, Priority::Essential)
        .await
        .expect("reserve whatsapp");
    guard.settle(wa, 1).await.expect("settle whatsapp");
    let _ = guard
        .reserve(user(7), WHATSAPP, 1, Priority::Essential)
        .await;
    let _ = guard
        .reserve(user(7), WHATSAPP, 1, Priority::DeadlineAlert)
        .await
        .expect("deadline alert");
    overrides_reach(&t, 1.0).await;

    let exported = points(&t);
    assert_eq!(
        exported,
        vec![
            point("ai_cost_usd", &[("model", "claude-haiku")], 0.000_04),
            point(
                "cost_guard_blocked",
                &[("kind", "ai"), ("limit", "soft")],
                1.0
            ),
            point(
                "cost_guard_blocked",
                &[("kind", "whatsapp"), ("limit", "hard")],
                1.0
            ),
            point("cost_guard_override", &[("reason", "deadline")], 1.0),
            point("whatsapp_messages", &[("category", "utility")], 1.0),
        ]
    );
    let allowed = ["kind", "limit", "reason", "model", "category"];
    for p in &exported {
        for (key, value) in &p.attrs {
            assert!(allowed.contains(&key.as_str()), "{key} on {}", p.metric);
            assert!(!value.contains(&user(7).to_string()));
        }
    }
}

/// Reports the p99 latency of `reserve` from 100 concurrent tasks sharing the
/// pool's 20 connections, once they are open; the figure that decides whether
/// the counters need a dedicated cache (p99 > 5 ms).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "measurement, run on demand"]
async fn reserve_p99_with_100_concurrent_tasks() {
    let _t = telemetry::init_for_test(config());
    let (_container, pool) = database(POOL_SIZE).await;
    let guard = Arc::new(CostGuard::new(pool, ai_budget(u64::MAX, u64::MAX)));

    let mut latencies = Vec::with_capacity(10_000);
    for round in 0..2 {
        let mut tasks = tokio::task::JoinSet::new();
        for task in 0..100 {
            let guard = Arc::clone(&guard);
            tasks.spawn(async move {
                let mut latencies = Vec::with_capacity(100);
                for _ in 0..100 {
                    let started = Instant::now();
                    let _ = guard
                        .reserve(user(task), AI, 1, Priority::Essential)
                        .await
                        .expect("reserve");
                    latencies.push(started.elapsed());
                }
                latencies
            });
        }
        let round_latencies = tasks.join_all().await.into_iter().flatten();
        // The first round opens the connections.
        if round == 1 {
            latencies.extend(round_latencies);
        }
    }
    latencies.sort_unstable();
    let p50 = latencies[latencies.len() / 2];
    let p99 = latencies[latencies.len() * 99 / 100];
    eprintln!("reserve over 100 tasks x 100 calls: p50 {p50:?}, p99 {p99:?}");
}
