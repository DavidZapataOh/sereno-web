//! What a debt really costs.

use time::Date;

/// What a debt costs its owner, counting only the costs that were recorded:
/// when some were not, it costs more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebtCost {
    Rate {
        /// The effective annual rate, with 8 decimals: `37_336_253` is
        /// 37.336253 %. In the currency of the debt.
        annual_e8: i64,
        standing: Standing,
        /// `false` when it counts from the day the ledger got to know it. It is
        /// too low when what was owed that day had interest to come in it.
        from_start: bool,
    },
    Unknown(CostUnknown),
}

/// Where a debt stands, by what was recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// The rate is what it costs if they pay it all that day. When interest for
    /// days to come is already charged that is far more than it will cost, so
    /// it does not tell which of two debts is dearer.
    Owed,
    PaidOff,
    /// More was paid than was recorded as owed, so there was interest nobody
    /// recorded, and there may be more to pay.
    PaidBeyondRecorded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CostUnknown {
    /// Nothing was received nor paid, or it is not a debt of theirs.
    NothingMoved,
    /// Nobody recorded interest nor fees. It does not mean there are none.
    NoCostRecorded,
    /// A cost was recorded in one movement with another debt, and whose it is
    /// is not known.
    SharedCost,
    /// Some cost was in another currency.
    OtherCurrency,
    /// No rate explains what moved, as on the day it was borrowed, or it is
    /// too high to tell.
    OutOfReach,
}

/// One, in the fixed point the rate is searched in.
const ONE: u128 = 1 << 62;

/// The least that what is worth one can be worth a day apart. A debt that grows
/// faster multiplies by more than 900 million in a year.
const LEAST: u128 = ONE / 1_000 * 945;

/// The annual rate, with 8 decimals, at which what was received, positive, is
/// worth what was paid, negative. Years have 365 days, as in the `XIRR` of
/// spreadsheets. `None` when there is no such rate, or it is out of reach. When
/// money came and went several times there can be more than one: it is any of
/// them.
///
/// <https://support.microsoft.com/en-us/office/xirr-function-de1242ec-6477-445b-b11b-a303ad9adc9d>
#[must_use]
pub fn effective_annual_cost(flows: &[(Date, i64)]) -> Option<i64> {
    let flows: Vec<_> = flows.iter().filter(|(_, amount)| *amount != 0).collect();
    let first = flows.iter().map(|(day, _)| *day).min()?;
    let last = flows.iter().map(|(day, _)| *day).max()?;
    let paid_less = match flows
        .iter()
        .map(|(_, amount)| i128::from(*amount))
        .sum::<i128>()
    {
        0 => return (first < last).then_some(0),
        received => received > 0,
    };
    // Counted from the end when they paid less than they received, so that a
    // day apart is always worth less than one.
    let days = |day: Date| {
        let apart = if paid_less { last - day } else { day - first };
        u32::try_from(apart.whole_days()).ok()
    };
    let flows = flows
        .iter()
        .map(|(day, amount)| Some((days(*day)?, *amount)));
    let flows = flows.collect::<Option<Vec<_>>>()?;
    let received_more = |daily| {
        flows
            .iter()
            .try_fold(0_i128, |worth, (days, amount)| {
                let one = i128::try_from(power(daily, *days)).ok()?;
                worth.checked_add(one.checked_mul(i128::from(*amount))?)
            })
            .map(|worth| worth > 0)
    };
    let (mut low, mut high) = (LEAST, ONE);
    if received_more(low)? == paid_less {
        return None;
    }
    while high - low > 1 {
        let middle = u128::midpoint(low, high);
        if received_more(middle)? == paid_less {
            high = middle;
        } else {
            low = middle;
        }
    }
    let year = power(high, 365);
    let grown = if paid_less {
        100_000_000 * year / ONE
    } else {
        (100_000_000 * ONE + year / 2) / year
    };
    Some(i64::try_from(grown).ok()? - 100_000_000)
}

/// `base` times itself, both in the fixed point and at most [`ONE`].
fn power(mut base: u128, mut exponent: u32) -> u128 {
    let times = |one: u128, other: u128| (one * other + ONE / 2) / ONE;
    let mut result = ONE;
    while exponent > 0 {
        if exponent & 1 == 1 {
            result = times(result, base);
        }
        base = times(base, base);
        exponent >>= 1;
    }
    result
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use time::{Duration, Month, macros::date};

    use super::*;

    #[test]
    fn the_example_of_the_xirr_documentation() {
        let flows = [
            (date!(2008 - 01 - 01), 10_000),
            (date!(2008 - 03 - 01), -2_750),
            (date!(2008 - 10 - 30), -4_250),
            (date!(2009 - 02 - 15), -3_250),
            (date!(2009 - 04 - 01), -2_750),
        ];
        assert_eq!(effective_annual_cost(&flows), Some(37_336_253));
    }

    #[test]
    fn what_was_paid_back_only_in_part_costs_less_than_nothing() {
        let start = date!(2020 - 01 - 01);
        let after = |days, paid: i64| {
            effective_annual_cost(&[(start, 100), (start + Duration::days(days), -paid)])
        };
        // 0.5 ^ (1 / 10) - 1 and 0.97 ^ 36.5 - 1.
        assert_eq!(after(3_650, 50), Some(-6_696_701));
        assert_eq!(after(10, 97), Some(-67_102_091));
    }

    #[derive(Clone, Copy)]
    enum Every {
        Days(i64),
        Month,
    }

    fn payment(start: Date, every: Every, number: i32) -> Date {
        match every {
            Every::Days(days) => start + Duration::days(days * i64::from(number)),
            Every::Month => {
                let months = i32::from(u8::from(start.month())) - 1 + number;
                let month = u8::try_from(months % 12 + 1).expect("a month");
                let month = Month::try_from(month).expect("a month");
                Date::from_calendar_date(start.year() + months / 12, month, start.day().min(28))
                    .expect("a day")
            }
        }
    }

    /// Received, paid each time, how often, how many times and the rate, which
    /// was worked out apart with 60 digits and another method.
    const CREDITS: [(Date, i64, i64, Every, i32, i64); 23] = [
        (
            date!(2024 - 11 - 27),
            1_817_000,
            105_991,
            Every::Days(1),
            24,
            3_251_288_319_554,
        ),
        (
            date!(2024 - 02 - 19),
            4_889_000,
            839_278,
            Every::Days(15),
            6,
            22_903_528,
        ),
        (
            date!(2025 - 01 - 09),
            67_510_000,
            6_075_900,
            Every::Month,
            12,
            15_517_983,
        ),
        (
            date!(2024 - 02 - 08),
            1_508_000,
            3_770_000,
            Every::Days(800),
            1,
            51_900_824,
        ),
        (
            date!(2024 - 03 - 12),
            571_000,
            33_308,
            Every::Days(1),
            24,
            3_250_892_524_193,
        ),
        (
            date!(2025 - 03 - 10),
            1_514_000,
            259_903,
            Every::Days(15),
            6,
            22_902_767,
        ),
        (
            date!(2025 - 10 - 07),
            76_642_000,
            12_134_983,
            Every::Month,
            12,
            272_372_441,
        ),
        (
            date!(2025 - 02 - 10),
            912_000,
            912_000,
            Every::Days(10),
            1,
            0,
        ),
        (
            date!(2025 - 07 - 24),
            1_386_000,
            69_300,
            Every::Days(1),
            24,
            23_918_099_104,
        ),
        (
            date!(2024 - 05 - 27),
            1_464_000,
            76_250,
            Every::Days(15),
            24,
            56_883_595,
        ),
        (
            date!(2024 - 11 - 11),
            14_507_000,
            765_647,
            Every::Month,
            36,
            59_933_418,
        ),
        (
            date!(2025 - 08 - 07),
            3_178_000,
            3_654_700,
            Every::Days(10),
            1,
            16_323_706_407,
        ),
        (
            date!(2025 - 07 - 14),
            2_511_000,
            138_105,
            Every::Days(1),
            20,
            2_785_220_452,
        ),
        (
            date!(2025 - 09 - 25),
            4_566_000,
            951_250,
            Every::Days(15),
            6,
            392_772_177,
        ),
        (
            date!(2025 - 06 - 28),
            42_175_000,
            228_447,
            Every::Month,
            240,
            2_772_486,
        ),
        (
            date!(2025 - 08 - 22),
            7_524_000,
            8_652_600,
            Every::Days(365),
            1,
            15_000_000,
        ),
        (
            date!(2024 - 09 - 11),
            1_199_000,
            54_954,
            Every::Days(1),
            24,
            1_585_858_232,
        ),
        (
            date!(2025 - 08 - 11),
            4_802_000,
            448_186,
            Every::Days(15),
            12,
            53_918_641,
        ),
        (
            date!(2024 - 12 - 17),
            38_740_000,
            306_691,
            Every::Month,
            240,
            7_514_630,
        ),
        (
            date!(2024 - 03 - 15),
            2_034_000,
            5_085_000,
            Every::Days(90),
            1,
            4_010_245_977,
        ),
        (
            date!(2024 - 12 - 16),
            2_202_000,
            110_100,
            Every::Days(1),
            24,
            23_918_099_104,
        ),
        (
            date!(2024 - 02 - 10),
            1_135_000,
            59_114,
            Every::Days(15),
            24,
            56_880_352,
        ),
        (
            date!(2025 - 08 - 09),
            45_580_000,
            1_443_366,
            Every::Month,
            60,
            32_996_385,
        ),
    ];

    #[test]
    fn credits_of_every_kind() {
        for (start, received, paid, every, times, rate) in CREDITS {
            let mut flows = vec![(start, received)];
            flows.extend((1..=times).map(|number| (payment(start, every, number), -paid)));
            let told = effective_annual_cost(&flows).expect("a rate");
            assert!(
                (told - rate).abs() <= 1 + rate / 1_000_000_000,
                "{told} is not {rate}"
            );
        }
    }

    #[test]
    fn what_has_no_rate_has_none() {
        let (start, end) = (date!(2026 - 01 - 01), date!(2026 - 01 - 11));
        for flows in [
            vec![],
            vec![(start, 100)],
            vec![(start, 0), (end, 0)],
            vec![(start, -100), (end, -100)],
            vec![(start, 100), (start, -110)],
            // Two and a half times in ten days.
            vec![(start, 100), (end, -250)],
        ] {
            assert_eq!(effective_annual_cost(&flows), None, "{flows:?}");
        }
    }

    proptest! {
        #[test]
        fn paying_more_or_sooner_costs_more(
            received in 1_000_000_i64..1_000_000_000,
            extra in 0_i64..100,
            days in 30_i64..2_000,
        ) {
            let start = date!(2026 - 01 - 01);
            let cost = |extra: i64, days| {
                let paid = received + received / 100 * extra;
                effective_annual_cost(&[(start, received), (start + Duration::days(days), -paid)])
            };
            prop_assert!(cost(extra, days) < cost(extra + 1, days));
            prop_assert!(cost(extra + 1, days + 1) < cost(extra + 1, days));
        }
    }
}
