use cost_guard::budget_day;
use jiff::{Timestamp, ToSpan, civil, tz::TimeZone};
use proptest::prelude::*;

fn ts(text: &str) -> Timestamp {
    text.parse().expect("valid RFC 3339 timestamp")
}

fn date(year: i16, month: i8, day: i8) -> civil::Date {
    civil::date(year, month, day)
}

fn tz(name: &str) -> TimeZone {
    TimeZone::get(name).expect("zone in the bundled database")
}

#[test]
fn bogota_day_boundary() {
    assert_eq!(
        budget_day(ts("2027-01-01T04:59:59Z")).date,
        date(2026, 12, 31)
    );
    assert_eq!(
        budget_day(ts("2027-01-01T05:00:00Z")).date,
        date(2027, 1, 1)
    );
    assert_eq!(
        budget_day(ts("2027-01-01T04:59:59Z")).ends_at,
        ts("2027-01-01T05:00:00Z")
    );
    assert_eq!(
        budget_day(ts("2027-01-01T05:00:00Z")).ends_at,
        ts("2027-01-02T05:00:00Z")
    );
}

proptest! {
    #[test]
    fn day_contains_now(secs in 0i64..4_102_444_800) {
        let now = Timestamp::from_second(secs).expect("in range");
        let d = budget_day(now);
        prop_assert!(now < d.ends_at && d.ends_at <= now + 24.hours());
        prop_assert_eq!(now.to_zoned(tz("America/Bogota")).date(), d.date);
    }
}
