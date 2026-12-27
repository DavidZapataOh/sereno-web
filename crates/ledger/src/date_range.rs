use time::Date;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a range must start before it ends")]
pub struct EmptyRange;

/// Days from `start` up to, and not including, `end`; without an end it is
/// still in force. Never empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateRange {
    start: Date,
    end: Option<Date>,
}

impl DateRange {
    /// # Errors
    /// Returns [`EmptyRange`] unless `start` is before `end`.
    pub fn new(start: Date, end: Option<Date>) -> Result<Self, EmptyRange> {
        if end.is_some_and(|end| end <= start) {
            return Err(EmptyRange);
        }
        Ok(Self { start, end })
    }

    #[must_use]
    pub const fn start(&self) -> Date {
        self.start
    }

    #[must_use]
    pub const fn end(&self) -> Option<Date> {
        self.end
    }
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;

    #[test]
    fn a_range_is_never_empty() {
        let day = date!(2026 - 01 - 15);
        assert_eq!(DateRange::new(day, Some(day)), Err(EmptyRange));
        assert_eq!(DateRange::new(day, day.previous_day()), Err(EmptyRange));
        assert!(DateRange::new(day, day.next_day()).is_ok());
        assert!(DateRange::new(day, None).is_ok());
    }
}
