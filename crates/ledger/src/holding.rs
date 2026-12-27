use std::collections::VecDeque;

use common::{Currency, Money, MoneyError};
use time::Date;

use crate::{Rate, text_enum::text_enum};

text_enum! {
    /// Which of the money held leaves first. The law fixes none: the taxpayer
    /// uses the one that suits their transactions
    /// ([Oficio DIAN 8230 de 2018](https://normograma.dian.gov.co/dian/compilacion/docs/oficio_dian_8230_2018.htm)).
    LotMethod {
        FirstInFirstOut = "first_in_first_out",
        WeightedAverage = "weighted_average",
    }
}

/// What one transaction added to the money a person holds in a currency
/// (positive) or took from it (negative). Money moved between their own
/// accounts does neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Movement {
    pub sequence: i64,
    pub amount: Money,
    /// The official rate of the day it happened.
    pub rate: Rate,
    /// Money held, or overdrawn, since before that day. What it cost is an
    /// estimate.
    pub opening: bool,
}

/// Money that came in together and what it was worth then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lot {
    /// Under [`LotMethod::WeightedAverage`], the oldest day averaged.
    pub since: Date,
    pub amount: Money,
    pub cost: Money,
    /// Some of it was already held on the day it was recorded.
    pub estimated: bool,
}

/// Money that left, and the lots it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disposal {
    pub sequence: i64,
    pub day: Date,
    pub lots: Vec<Lot>,
    /// What the lots cost, at the official rates of the days they came in.
    pub cost: Money,
    /// What they were worth at the official rate of the day they left.
    pub value: Money,
    /// What left beyond the money known to be held. When it came in is not
    /// known, so it is in neither `cost` nor `value`.
    pub uncovered: Money,
}

impl Disposal {
    /// The exchange difference: gained when positive, lost when negative.
    /// What the bank or wallet charged for converting is not part of it
    /// ([art. 288 ET](https://normograma.dian.gov.co/dian/compilacion/docs/estatuto_tributario.htm)).
    ///
    /// # Errors
    /// Returns [`MoneyError`] when it does not fit.
    pub fn difference(&self) -> Result<Money, MoneyError> {
        self.value.checked_add(self.cost.checked_neg()?)
    }
}

/// A person's money in one currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holding {
    /// What is left, oldest first.
    pub lots: Vec<Lot>,
    /// What left without being known to be held, or was overdrawn from the
    /// start, and has not come in since.
    pub uncovered: Money,
    pub disposals: Vec<Disposal>,
}

impl Holding {
    /// Follows `movements`, in any order, from the first day to the last. On
    /// one day, money comes in before it leaves.
    ///
    /// # Errors
    /// Returns [`MoneyError`] when `movements` mix currencies or an amount
    /// does not fit.
    pub fn follow(
        currency: Currency,
        quote: Currency,
        mut movements: Vec<Movement>,
        method: LotMethod,
    ) -> Result<Self, MoneyError> {
        movements.sort_by_key(|movement| {
            let leaves = movement.amount.amount_minor() < 0;
            (movement.rate.day, leaves, movement.sequence)
        });
        let mut lots = VecDeque::new();
        let mut uncovered = Money::new(0, currency);
        let mut disposals = Vec::new();
        for movement in movements {
            let Movement { amount, rate, .. } = movement;
            if amount.amount_minor() < 0 && movement.opening {
                // Owed since before that day: nothing leaves on it.
                uncovered = uncovered.checked_add(amount.checked_neg()?)?;
            } else if amount.amount_minor() < 0 {
                let mut left = amount.checked_neg()?;
                let mut disposal = Disposal {
                    sequence: movement.sequence,
                    day: rate.day,
                    lots: Vec::new(),
                    cost: Money::new(0, quote),
                    value: Money::new(0, quote),
                    uncovered: Money::new(0, currency),
                };
                let mut covered = Money::new(0, currency);
                while left.amount_minor() > 0
                    && let Some(taken) = take(&mut lots, left)?
                {
                    left = left.checked_add(taken.amount.checked_neg()?)?;
                    covered = covered.checked_add(taken.amount)?;
                    disposal.cost = disposal.cost.checked_add(taken.cost)?;
                    disposal.lots.push(taken);
                }
                disposal.value = rate.convert(covered)?;
                disposal.uncovered = left;
                uncovered = uncovered.checked_add(left)?;
                disposals.push(disposal);
            } else {
                let found = amount.amount_minor().min(uncovered.amount_minor());
                let found = Money::new(-found, currency);
                uncovered = uncovered.checked_add(found)?;
                let amount = amount.checked_add(found)?;
                if amount.amount_minor() > 0 {
                    let lot = Lot {
                        since: rate.day,
                        amount,
                        cost: rate.convert(amount)?,
                        estimated: movement.opening,
                    };
                    add(&mut lots, lot, method)?;
                }
            }
        }
        Ok(Self {
            lots: lots.into(),
            uncovered,
            disposals,
        })
    }
}

fn add(lots: &mut VecDeque<Lot>, lot: Lot, method: LotMethod) -> Result<(), MoneyError> {
    match (method, lots.front_mut()) {
        (LotMethod::WeightedAverage, Some(pool)) => {
            pool.amount = pool.amount.checked_add(lot.amount)?;
            pool.cost = pool.cost.checked_add(lot.cost)?;
            pool.estimated |= lot.estimated;
        }
        _ => lots.push_back(lot),
    }
    Ok(())
}

/// Takes up to `wanted` from the oldest lot. Its cost is split in proportion,
/// to the cent, and what is left keeps the rest, so none is lost or made up.
fn take(lots: &mut VecDeque<Lot>, wanted: Money) -> Result<Option<Lot>, MoneyError> {
    let Some(lot) = lots.front_mut() else {
        return Ok(None);
    };
    if lot.amount.amount_minor() <= wanted.amount_minor() {
        return Ok(lots.pop_front());
    }
    let [cost, part, whole] = [lot.cost, wanted, lot.amount].map(|m| i128::from(m.amount_minor()));
    let share =
        i64::try_from((cost * part + whole / 2) / whole).map_err(|_| MoneyError::Overflow)?;
    let taken = Lot {
        amount: wanted,
        cost: Money::new(share, lot.cost.currency()),
        ..*lot
    };
    lot.amount = lot.amount.checked_add(taken.amount.checked_neg()?)?;
    lot.cost = lot.cost.checked_add(taken.cost.checked_neg()?)?;
    Ok(Some(taken))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use time::{Duration, macros::date};

    use super::*;

    const FIRST: Date = date!(2026 - 01 - 01);
    const METHODS: [LotMethod; 2] = [LotMethod::FirstInFirstOut, LotMethod::WeightedAverage];

    fn movement(sequence: i64, day: Date, cents: i64, rate: &str) -> Movement {
        Movement {
            sequence,
            amount: Money::new(cents, Currency::USD),
            rate: Rate {
                base: Currency::USD,
                quote: Currency::COP,
                day,
                value: rate.parse().expect("a rate"),
            },
            opening: false,
        }
    }

    fn follow(movements: &[Movement], method: LotMethod) -> Holding {
        Holding::follow(Currency::USD, Currency::COP, movements.to_vec(), method).expect("fits")
    }

    fn differences(holding: &Holding) -> Vec<i64> {
        let difference = |disposal: &Disposal| disposal.difference().expect("fits").amount_minor();
        holding.disposals.iter().map(difference).collect()
    }

    #[test]
    fn each_method_takes_its_own_lots() {
        // USD 100 at 4,000, USD 100 at 3,600, then USD 150 leave at 3,800.
        let movements = [
            movement(1, date!(2026 - 01 - 10), 10_000, "4000"),
            movement(2, date!(2026 - 02 - 10), 10_000, "3600"),
            movement(3, date!(2026 - 03 - 10), -15_000, "3800"),
        ];
        // Worth 570,000. First in first out: 400,000 + 180,000 = 580,000.
        let first = follow(&movements, LotMethod::FirstInFirstOut);
        assert_eq!(differences(&first), [-1_000_000]);
        assert_eq!(first.disposals[0].lots.len(), 2);
        assert_eq!(first.lots[0].since, date!(2026 - 02 - 10));
        assert_eq!(first.lots[0].cost, Money::new(18_000_000, Currency::COP));
        // Average: 150 × 3,800 = 570,000.
        let average = follow(&movements, LotMethod::WeightedAverage);
        assert_eq!(differences(&average), [0]);
        assert_eq!(average.lots[0].cost, Money::new(19_000_000, Currency::COP));
    }

    #[test]
    fn money_that_comes_and_goes_on_one_day_makes_no_difference() {
        let day = date!(2026 - 03 - 10);
        let movements = [
            movement(1, day, -10_000, "3800"),
            movement(2, day, 10_000, "3800"),
        ];
        for method in METHODS {
            let holding = follow(&movements, method);
            assert_eq!(differences(&holding), [0]);
            assert_eq!(holding.disposals[0].uncovered.amount_minor(), 0);
            assert_eq!(holding.lots, []);
        }
    }

    #[test]
    fn what_was_never_seen_coming_in_makes_no_difference() {
        let movements = [
            movement(1, date!(2026 - 01 - 10), 4_000, "4000"),
            movement(2, date!(2026 - 02 - 10), -10_000, "3500"),
            movement(3, date!(2026 - 03 - 10), 7_000, "3000"),
        ];
        for method in METHODS {
            let holding = follow(&movements, method);
            // Only the USD 40 known: 140,000 − 160,000.
            assert_eq!(differences(&holding), [-2_000_000]);
            assert_eq!(holding.disposals[0].uncovered.amount_minor(), 6_000);
            // The balance: 40 − 100 + 70.
            assert_eq!(holding.lots[0].amount.amount_minor(), 1_000);
            assert_eq!(holding.lots[0].cost.amount_minor(), 3_000_000);
            assert_eq!(holding.uncovered.amount_minor(), 0);
        }
    }

    #[test]
    fn an_account_overdrawn_from_the_start_disposes_of_nothing() {
        let overdrawn = Movement {
            opening: true,
            ..movement(2, date!(2026 - 03 - 10), -5_000, "3800")
        };
        let mut movements = vec![
            movement(1, date!(2026 - 01 - 10), 10_000, "4000"),
            overdrawn,
        ];
        for method in METHODS {
            let holding = follow(&movements, method);
            assert_eq!(holding.disposals, []);
            assert_eq!(holding.lots[0].amount, Money::new(10_000, Currency::USD));
            assert_eq!(holding.uncovered, Money::new(5_000, Currency::USD));
        }
        movements.push(movement(3, date!(2026 - 04 - 10), 5_000, "3900"));
        for method in METHODS {
            let holding = follow(&movements, method);
            assert_eq!(holding.uncovered, Money::new(0, Currency::USD));
            assert_eq!(holding.lots.len(), 1);
        }
    }

    #[test]
    fn a_cost_taken_from_an_opening_balance_says_it_is_an_estimate() {
        let opening = Movement {
            opening: true,
            ..movement(1, date!(2026 - 02 - 10), 5_000, "4000")
        };
        let movements = [
            movement(2, date!(2026 - 01 - 10), 5_000, "3900"),
            opening,
            movement(3, date!(2026 - 03 - 10), -7_000, "3800"),
        ];
        let estimated = |method| {
            let holding = follow(&movements, method);
            let taken = holding.disposals[0].lots.iter().map(|lot| lot.estimated);
            taken.collect::<Vec<_>>()
        };
        assert_eq!(estimated(LotMethod::FirstInFirstOut), [false, true]);
        assert_eq!(estimated(LotMethod::WeightedAverage), [true]);
    }

    #[test]
    fn refuses_mixed_currencies_and_amounts_that_do_not_fit() {
        let pesos = Movement {
            amount: Money::new(1, Currency::COP),
            ..movement(1, FIRST, 1, "4000")
        };
        let holding = |movement| {
            let method = LotMethod::FirstInFirstOut;
            Holding::follow(Currency::USD, Currency::COP, vec![movement], method)
        };
        assert!(matches!(
            holding(pesos),
            Err(MoneyError::CurrencyMismatch { .. })
        ));
        for cents in [i64::MAX, i64::MIN] {
            let movement = movement(1, FIRST, cents, "4000");
            assert_eq!(holding(movement), Err(MoneyError::Overflow), "{cents}");
        }
    }

    prop_compose! {
        fn history()(steps in prop::collection::vec(
            (0..40_i64, prop_oneof![1..5_000_000_i64, -5_000_000..0_i64], 100_000_000_000..600_000_000_000_i64),
            1..40,
        )) -> Vec<Movement> {
            let rates: Vec<i64> = steps.iter().map(|step| step.2).collect();
            steps.iter().zip(1..).map(|((day, cents, _), sequence)| {
                // One rate for each day.
                let e8 = rates[usize::try_from(*day).expect("small") % rates.len()];
                let mut movement = movement(sequence, FIRST + Duration::days(*day), *cents, "1");
                movement.rate.value = crate::RateValue::from_e8(e8).expect("positive");
                movement
            }).collect()
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

        #[test]
        fn no_dollar_and_no_peso_is_lost_or_made_up(movements in history()) {
            let balance: i64 = movements.iter().map(|movement| movement.amount.amount_minor()).sum();
            for method in METHODS {
                let holding = follow(&movements, method);
                let lots = || holding.disposals.iter().flat_map(|disposal| &disposal.lots).chain(&holding.lots);
                prop_assert!(lots().all(|lot| lot.amount.amount_minor() > 0 && lot.cost.amount_minor() >= 0));
                let held: i64 = holding.lots.iter().map(|lot| lot.amount.amount_minor()).sum();
                prop_assert_eq!(held - holding.uncovered.amount_minor(), balance);
                prop_assert!(held == 0 || holding.uncovered.amount_minor() == 0);
                for disposal in &holding.disposals {
                    let taken: i64 = disposal.lots.iter().map(|lot| lot.amount.amount_minor()).sum();
                    let left = movements.iter().find(|movement| movement.sequence == disposal.sequence).expect("its movement");
                    prop_assert_eq!(taken + disposal.uncovered.amount_minor(), -left.amount.amount_minor());
                    let cost: i64 = disposal.lots.iter().map(|lot| lot.cost.amount_minor()).sum();
                    prop_assert_eq!(cost, disposal.cost.amount_minor());
                    prop_assert!(disposal.lots.iter().all(|lot| lot.since <= disposal.day));
                }
            }
            // What came in cost the same however it leaves.
            let cost = |method| {
                let holding = follow(&movements, method);
                let left: i64 = holding.lots.iter().map(|lot| lot.cost.amount_minor()).sum();
                left + holding.disposals.iter().map(|disposal| disposal.cost.amount_minor()).sum::<i64>()
            };
            prop_assert_eq!(cost(METHODS[0]), cost(METHODS[1]));
        }

        #[test]
        fn the_order_they_were_recorded_in_does_not_matter(movements in history()) {
            for method in METHODS {
                let mut reversed = movements.clone();
                reversed.reverse();
                prop_assert_eq!(follow(&movements, method), follow(&reversed, method));
            }
        }
    }
}
