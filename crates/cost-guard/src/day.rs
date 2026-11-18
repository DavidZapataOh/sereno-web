use std::sync::LazyLock;

use jiff::{Timestamp, civil, tz::TimeZone};

static BOGOTA: LazyLock<TimeZone> = LazyLock::new(|| {
    TimeZone::get("America/Bogota").expect("America/Bogota is in the bundled tz database")
});

/// Calendar day in Colombia over which a user's spend accumulates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BudgetDay {
    pub date: civil::Date,
    /// Start of the next day in America/Bogota, exclusive.
    pub ends_at: Timestamp,
}

/// Returns the America/Bogota calendar day containing `now`.
///
/// # Panics
///
/// Panics if `now` falls on the last day jiff can represent (9999-12-31).
#[must_use]
pub fn budget_day(now: Timestamp) -> BudgetDay {
    let zoned = now.to_zoned(BOGOTA.clone());
    let ends_at = zoned
        .tomorrow()
        .and_then(|next| next.start_of_day())
        .expect("next day is within jiff's supported range")
        .timestamp();
    BudgetDay {
        date: zoned.date(),
        ends_at,
    }
}
