//! Keeping the official rates complete, against a local server that answers
//! as both sources do. Needs a Docker daemon (`store::testing`).

mod fake_sources;

use common::Currency::{COP, USD};
use sqlx::PgPool;
use store::{
    Store,
    testing::{Container, database, pool_as},
};
use time::{Date, OffsetDateTime, macros::date};
use worker::official_rates::{
    DATOS_ABIERTOS, FIRST_DAY, LoadError, SUPERFINANCIERA, Sources, load,
};

use fake_sources::{Periods, Shared, serve};

struct Test {
    _container: Container,
    admin: PgPool,
    store: Store,
    sources: Sources,
    world: Shared,
}

/// Two long periods, then a day of its own.
fn history() -> Periods {
    vec![
        (date!(1991 - 12 - 02), date!(1999 - 12 - 31), "3300"),
        (date!(2000 - 01 - 01), date!(2026 - 12 - 22), "3400"),
        (WEDNESDAY, WEDNESDAY, "3472.7"),
    ]
}
const WEDNESDAY: Date = date!(2026 - 12 - 23);
const THURSDAY: Date = date!(2026 - 12 - 24);
const FRIDAY: Date = date!(2026 - 12 - 25);

impl Test {
    async fn start() -> Self {
        let (sources, world) = serve().await;
        let (container, admin) = database(1).await;
        Self {
            _container: container,
            store: Store::new(pool_as(&admin, "app_worker", 2).await),
            admin,
            sources,
            world,
        }
    }

    fn publish(&self, listed: Option<Periods>, certified: Option<Periods>) {
        let mut world = self.world.lock().expect("not poisoned");
        (world.listed, world.certified) = (listed, certified);
    }

    async fn load(&self, today: Date) -> Result<Option<Date>, LoadError> {
        load(&self.store, &self.sources, today).await?;
        Ok(self
            .store
            .official_rates_complete_until(USD, COP, FIRST_DAY)
            .await?)
    }

    /// The rate of `day` and how many sources gave it.
    async fn saved(&self, day: Date) -> Option<(String, i64)> {
        let rate = self
            .store
            .official_rate(USD, COP, day)
            .await
            .expect("read")?;
        let sources =
            sqlx::query_scalar("SELECT count(*) FROM exchange_rate_source WHERE day = $1")
                .bind(day)
                .fetch_one(&self.admin)
                .await
                .expect("count");
        Some((rate.value.to_string(), sources))
    }
}

fn rate(value: &str, sources: i64) -> (String, i64) {
    (value.to_owned(), sources)
}

/// The history and one more day.
fn then(day: Date, value: &'static str) -> Periods {
    let mut periods = history();
    periods.push((day, day, value));
    periods
}

#[tokio::test]
async fn the_first_run_loads_everything_and_the_next_only_what_is_new() {
    let test = Test::start().await;
    test.publish(Some(history()), Some(history()));
    assert_eq!(test.load(WEDNESDAY).await.expect("load"), Some(WEDNESDAY));
    assert_eq!(
        test.saved(date!(1991 - 12 - 02)).await,
        Some(rate("3300", 1))
    );
    assert_eq!(
        test.saved(date!(2026 - 12 - 22)).await,
        Some(rate("3400", 2))
    );
    assert_eq!(test.saved(WEDNESDAY).await, Some(rate("3472.7", 2)));
    // The service answered for tomorrow with today's.
    assert_eq!(test.saved(THURSDAY).await, None);

    let published = then(THURSDAY, "3450.9");
    test.publish(Some(published.clone()), Some(published));
    assert_eq!(test.load(WEDNESDAY).await.expect("load"), Some(THURSDAY));
    assert_eq!(test.saved(THURSDAY).await, Some(rate("3450.9", 2)));

    let asked = || test.world.lock().expect("not poisoned").asked;
    let before = asked();
    assert_eq!(test.load(WEDNESDAY).await.expect("load"), Some(THURSDAY));
    assert_eq!(asked(), before, "nothing is missing, so no one is asked");
}

#[tokio::test]
async fn one_source_is_enough_and_the_other_confirms_later() {
    let test = Test::start().await;
    test.publish(Some(history()), Some(history()));
    test.load(WEDNESDAY).await.expect("load");

    let published = then(THURSDAY, "3450.9");
    test.publish(None, Some(published.clone()));
    let error = test.load(WEDNESDAY).await.expect_err("one is down");
    assert!(matches!(error, LoadError::Source(_)), "{error}");
    assert_eq!(test.saved(THURSDAY).await, Some(rate("3450.9", 1)));
    // The one that already answered is not asked again.
    test.publish(Some(published), None);
    test.load(WEDNESDAY).await.expect("load");
    assert_eq!(test.saved(THURSDAY).await, Some(rate("3450.9", 2)));

    test.publish(None, None);
    let error = test.load(THURSDAY).await.expect_err("both are down");
    assert!(matches!(error, LoadError::Source(_)), "{error}");
}

#[tokio::test]
async fn nothing_is_saved_while_the_sources_disagree() {
    let test = Test::start().await;
    test.publish(Some(history()), Some(history()));
    test.load(WEDNESDAY).await.expect("load");
    test.publish(
        Some(then(THURSDAY, "3450.9")),
        Some(then(THURSDAY, "3450.91")),
    );
    let error = test.load(WEDNESDAY).await.expect_err("they disagree");
    assert_eq!(
        error.to_string(),
        "there are two rates for 2026-12-24: 3450.91 and 3450.9"
    );
    assert_eq!(test.saved(THURSDAY).await, None);
}

#[tokio::test]
async fn a_large_change_needs_both_sources() {
    let test = Test::start().await;
    test.publish(Some(history()), Some(history()));
    test.load(WEDNESDAY).await.expect("load");

    // 5.1 % up, from either source alone.
    let jump = then(THURSDAY, "3650");
    test.publish(Some(history()), Some(jump.clone()));
    let error = test.load(WEDNESDAY).await.expect_err("only one says so");
    assert_eq!(
        error.to_string(),
        "the rate of 2026-12-24 went from 3472.7 to 3650, and only one source says so"
    );
    // While the other is down it is worth another try.
    for (listed, certified) in [(Some(jump.clone()), None), (None, Some(jump.clone()))] {
        test.publish(listed, certified);
        let error = test.load(WEDNESDAY).await.expect_err("one is down");
        assert!(matches!(error, LoadError::Source(_)), "{error}");
    }
    assert_eq!(test.saved(THURSDAY).await, None);

    test.publish(Some(jump.clone()), Some(jump));
    test.load(WEDNESDAY).await.expect("both say so");
    assert_eq!(test.saved(THURSDAY).await, Some(rate("3650", 2)));
}

#[tokio::test]
async fn an_old_large_change_is_confirmed_on_the_first_run() {
    let test = Test::start().await;
    let history = vec![
        (date!(1991 - 12 - 02), date!(2020 - 03 - 09), "3584.58"),
        (date!(2020 - 03 - 10), date!(2020 - 03 - 10), "3803.6"),
        (date!(2020 - 03 - 11), WEDNESDAY, "3750"),
    ];
    test.publish(Some(history.clone()), Some(history));
    test.load(WEDNESDAY).await.expect("load");
    assert_eq!(
        test.saved(date!(2020 - 03 - 10)).await,
        Some(rate("3803.6", 2))
    );
}

#[tokio::test]
async fn a_disagreement_holds_back_only_its_day_and_time_does_not_settle_it() {
    let test = Test::start().await;
    test.publish(Some(history()), Some(history()));
    test.load(WEDNESDAY).await.expect("load");
    let (mut listed, mut certified) = (then(THURSDAY, "3450.9"), then(THURSDAY, "3465"));
    for periods in [&mut listed, &mut certified] {
        periods.push((FRIDAY, date!(2027 - 01 - 20), "3460"));
    }
    test.publish(Some(listed), Some(certified.clone()));
    for today in [THURSDAY, date!(2026 - 12 - 31), date!(2027 - 01 - 15)] {
        let error = test.load(today).await.expect_err("they disagree");
        assert!(matches!(error, LoadError::Disagreement { .. }), "{error}");
        assert_eq!(test.saved(THURSDAY).await, None);
        let tomorrow = today.next_day().expect("a day");
        assert_eq!(test.saved(tomorrow).await, Some(rate("3460", 2)));
        // The alert reads this one: the hole keeps it firing.
        let complete = test
            .store
            .official_rates_complete_until(USD, COP, FIRST_DAY)
            .await;
        assert_eq!(complete.expect("read"), Some(WEDNESDAY));
    }
    test.publish(Some(certified.clone()), Some(certified));
    let complete = test.load(date!(2027 - 01 - 15)).await.expect("corrected");
    assert_eq!(complete, Some(date!(2027 - 01 - 16)));
    assert_eq!(test.saved(THURSDAY).await, Some(rate("3465", 2)));
}

#[tokio::test]
async fn a_disputed_day_needs_both_sources_however_long_after() {
    let test = Test::start().await;
    test.publish(Some(history()), Some(history()));
    test.load(WEDNESDAY).await.expect("load");
    let january = date!(2027 - 01 - 15);
    let (mut listed, mut certified) = (then(THURSDAY, "3450.9"), then(THURSDAY, "3465"));
    for periods in [&mut listed, &mut certified] {
        periods.push((FRIDAY, date!(2027 - 01 - 20), "3460"));
    }
    test.publish(Some(listed.clone()), Some(certified.clone()));
    test.load(THURSDAY).await.expect_err("they disagree");
    for (listed, certified) in [(Some(listed), None), (None, Some(certified))] {
        test.publish(listed, certified);
        let error = test.load(january).await.expect_err("one is down");
        assert!(matches!(error, LoadError::Source(_)), "{error}");
        assert_eq!(test.saved(THURSDAY).await, None);
    }
}

#[tokio::test]
async fn a_disputed_day_does_not_hold_back_the_next_for_good() {
    let test = Test::start().await;
    test.publish(Some(history()), Some(history()));
    test.load(WEDNESDAY).await.expect("load");
    let (mut listed, mut certified) = (then(THURSDAY, "3450.9"), then(THURSDAY, "3465"));
    test.publish(Some(listed.clone()), Some(certified.clone()));
    test.load(WEDNESDAY).await.expect_err("they disagree");
    // Nobody loads for three weeks.
    for periods in [&mut listed, &mut certified] {
        periods.push((FRIDAY, FRIDAY, "3460"));
        periods.push((date!(2026 - 12 - 26), date!(2027 - 01 - 20), "3470"));
    }
    test.publish(Some(listed), Some(certified));
    let error = test.load(date!(2027 - 01 - 15)).await.expect_err("still");
    assert!(
        matches!(error, LoadError::Disagreement { day: THURSDAY, .. }),
        "{error}"
    );
    assert_eq!(test.saved(FRIDAY).await, Some(rate("3460", 2)));
    assert_eq!(
        test.saved(date!(2026 - 12 - 27)).await,
        Some(rate("3470", 2))
    );
}

#[tokio::test]
async fn a_rate_that_was_only_late_is_not_disputed() {
    let test = Test::start().await;
    test.publish(Some(history()), Some(history()));
    test.load(WEDNESDAY).await.expect("load");
    test.publish(Some(then(THURSDAY, "3450.9")), Some(history()));
    let error = test.load(WEDNESDAY).await.expect_err("not certified yet");
    assert!(
        matches!(error, LoadError::Uncertified { day: THURSDAY }),
        "{error}"
    );
    test.publish(Some(then(THURSDAY, "3450.9")), None);
    test.load(WEDNESDAY).await.expect_err("one is down");
    assert_eq!(test.saved(THURSDAY).await, Some(rate("3450.9", 1)));
}

/// The first load, with a jump and then many days, some of it while the
/// Superfinanciera is down.
#[tokio::test]
async fn a_first_load_that_failed_halfway_ends_on_the_next_run() {
    let test = Test::start().await;
    let mut history = vec![
        (FIRST_DAY, date!(2020 - 03 - 09), "3584.58"),
        (date!(2020 - 03 - 10), date!(2026 - 10 - 31), "3803.6"),
    ];
    let mut day = date!(2026 - 11 - 01);
    while day <= WEDNESDAY {
        history.push((day, day, "3750"));
        day = day.next_day().expect("a day");
    }
    test.publish(Some(history.clone()), None);
    let error = test.load(WEDNESDAY).await.expect_err("one is down");
    assert!(matches!(error, LoadError::Source(_)), "{error}");
    assert_eq!(test.saved(date!(2020 - 03 - 10)).await, None);

    test.publish(Some(history.clone()), Some(history));
    let asked = || test.world.lock().expect("not poisoned").asked;
    let before = asked();
    assert_eq!(test.load(WEDNESDAY).await.expect("load"), Some(WEDNESDAY));
    // The list, the jump, the last week and tomorrow.
    assert_eq!(asked() - before, 10);
}

/// One answer that is always wrong, for a day that needs it.
#[tokio::test]
async fn a_wrong_answer_for_a_day_does_not_stop_the_questions_about_others() {
    let test = Test::start().await;
    test.publish(Some(history()), Some(history()));
    test.load(WEDNESDAY).await.expect("load");
    let mut periods = then(THURSDAY, "3650");
    periods.push((FRIDAY, FRIDAY, "3660"));
    test.publish(Some(periods.clone()), Some(periods));
    test.world.lock().expect("not poisoned").wrong_on = Some(THURSDAY);
    let error = test.load(THURSDAY).await.expect_err("one is wrong");
    assert!(matches!(error, LoadError::Source(_)), "{error}");
    assert_eq!(test.saved(THURSDAY).await, None);
    assert_eq!(test.saved(FRIDAY).await, Some(rate("3660", 2)));
}

#[tokio::test]
async fn a_history_without_its_beginning_is_not_complete() {
    let test = Test::start().await;
    let recent = history().split_off(1);
    test.publish(Some(recent.clone()), Some(recent));
    assert_eq!(test.load(WEDNESDAY).await.expect("load"), None);
    assert_eq!(test.saved(WEDNESDAY).await, Some(rate("3472.7", 2)));
}

#[tokio::test]
async fn a_disagreement_with_a_saved_rate_does_not_stop_the_next_ones() {
    let test = Test::start().await;
    test.publish(Some(history()), Some(history()));
    test.load(WEDNESDAY).await.expect("load");
    test.publish(None, Some(then(THURSDAY, "3450.9")));
    test.load(WEDNESDAY).await.expect_err("one is down");

    let (mut listed, mut certified) = (then(THURSDAY, "3465"), then(THURSDAY, "3450.9"));
    for periods in [&mut listed, &mut certified] {
        periods.push((FRIDAY, FRIDAY, "3460"));
    }
    test.publish(Some(listed), Some(certified));
    let error = test.load(THURSDAY).await.expect_err("they disagree");
    assert!(matches!(error, LoadError::Disagreement { .. }), "{error}");
    assert_eq!(test.saved(THURSDAY).await, Some(rate("3450.9", 1)));
    assert_eq!(test.saved(FRIDAY).await, Some(rate("3460", 2)));
}

#[tokio::test]
async fn a_rate_said_to_last_too_long_is_not_believed() {
    let test = Test::start().await;
    test.publish(Some(history()), Some(history()));
    test.load(WEDNESDAY).await.expect("load");
    let mut listed = history();
    listed.push((THURSDAY, date!(2027 - 12 - 24), "3450.9"));
    test.publish(Some(listed), Some(then(THURSDAY, "3450.9")));
    let complete = test.load(WEDNESDAY).await.expect("tomorrow's is right");
    assert_eq!(complete, Some(THURSDAY));
    let error = test.load(THURSDAY).await.expect_err("not certified");
    assert!(
        matches!(error, LoadError::Uncertified { day: FRIDAY }),
        "{error}"
    );
    assert_eq!(test.saved(FRIDAY).await, None);
}

/// Asks the real sources for the whole history. Runs once a week, not on
/// every change (`.github/workflows/official-rates.yml`).
#[tokio::test]
#[ignore = "calls datos.gov.co and the Superfinanciera"]
async fn the_real_sources_answer_as_expected() {
    let (_container, admin) = database(1).await;
    let store = Store::new(pool_as(&admin, "app_worker", 2).await);
    let sources = Sources::new(DATOS_ABIERTOS, SUPERFINANCIERA).expect("client");
    let today = OffsetDateTime::now_utc().date();
    load(&store, &sources, today).await.expect("load");
    let last = store
        .official_rates_complete_until(USD, COP, FIRST_DAY)
        .await
        .expect("read")
        .expect("rates");
    assert!(last >= today, "{last}");
    for (day, value) in [
        (date!(1991 - 12 - 02), "643.42"),
        (date!(2018 - 01 - 01), "2984"),
        (date!(2020 - 03 - 10), "3803.6"),
        (date!(2026 - 11 - 15), "3316.7"),
    ] {
        let rate = store.official_rate(USD, COP, day).await.expect("read");
        assert_eq!(rate.expect("saved").value.to_string(), value, "{day}");
    }
    let (days, span): (i64, i32) =
        sqlx::query_as("SELECT count(*), max(day) - min(day) + 1 FROM exchange_rate")
            .fetch_one(&admin)
            .await
            .expect("count");
    assert_eq!(days, i64::from(span), "no day is missing");
}
