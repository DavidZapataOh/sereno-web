//! What somebody who works on their own pays to health, pension and occupational risks.

use common::{Currency, Money};
use fiscal::{
    Activity, Business, ContributionFacts, Contributions, Exemption, FiscalError, RiskClass,
    package,
};
use proptest::prelude::*;

const WAGE: i64 = 1_750_905;

const fn month(fees: i64) -> ContributionFacts {
    ContributionFacts {
        month: 11,
        fees: Money::new(fees * 100, Currency::COP),
        business: Vec::new(),
        days: 30,
        risk: Some(RiskClass::I),
        pension_exempt: None,
        pension_transition: false,
    }
}

fn contributions(facts: &ContributionFacts) -> Result<Contributions<'static>, FiscalError> {
    package("co-2026")
        .expect("the package")
        .contributions(facts)
}

fn answer(facts: &ContributionFacts) -> Contributions<'static> {
    contributions(facts).expect("an answer")
}

const fn pesos(amount: Money) -> i64 {
    assert!(amount.amount_minor() % 100 == 0);
    amount.amount_minor() / 100
}

#[test]
fn the_base_is_two_fifths_of_the_fees_between_one_and_25_minimum_wages() {
    for (fees, base) in [
        (0, WAGE),
        (WAGE * 5 / 2, WAGE),
        (4_377_265, 1_750_906),
        (4_800_000, 1_920_000),
        // 1,920,000.4 goes up to the next peso.
        (4_800_001, 1_920_001),
        (109_431_560, 43_772_624),
        (109_431_563, 25 * WAGE),
        (900_000_000, 25 * WAGE),
    ] {
        assert_eq!(pesos(answer(&month(fees)).base.amount), base, "{fees}");
    }
}

#[test]
fn they_must_contribute_from_one_minimum_wage() {
    assert!(!answer(&month(WAGE - 1)).required.met);
    assert!(answer(&month(WAGE)).required.met);
    // Ten days at the pace of the minimum wage.
    let ten = |fees| ContributionFacts {
        days: 10,
        ..month(fees)
    };
    assert!(!answer(&ten(WAGE / 3 - 1)).required.met);
    assert!(answer(&ten(WAGE / 3)).required.met);
}

#[test]
fn part_of_a_month_has_its_part_of_the_minimum() {
    for (days, base) in [(1, 58_364), (10, 583_635), (29, 1_692_542), (30, WAGE)] {
        let facts = ContributionFacts { days, ..month(0) };
        let answer = answer(&facts);
        assert_eq!(pesos(answer.base.amount), base, "{days}");
        assert_eq!(answer.base.minimum.amount, answer.base.amount);
        assert_eq!(answer.part_of_month.met, days < 30, "{days}");
        assert_eq!(pesos(answer.base.maximum.amount), 25 * WAGE);
    }
}

#[test]
fn the_funds_start_at_four_minimum_wages_and_grow_from_sixteen() {
    let rates = |base: i64| {
        // Two fifths of it are the base, rounded up.
        let answer = answer(&month(base * 5 / 2));
        assert_eq!(pesos(answer.base.amount), base);
        let rate = |fund: Option<fiscal::Contribution<'_>>| fund.map(|fund| fund.rate);
        (rate(answer.solidarity_fund), rate(answer.subsistence_fund))
    };
    assert_eq!(rates(4 * WAGE - 1), (None, None));
    for (base, subsistence) in [
        (4 * WAGE, 5_000),
        (16 * WAGE - 1, 5_000),
        (16 * WAGE, 7_000),
        (17 * WAGE, 7_000),
        (17 * WAGE + 1, 9_000),
        (18 * WAGE, 9_000),
        (18 * WAGE + 1, 11_000),
        (19 * WAGE, 11_000),
        (19 * WAGE + 1, 13_000),
        (20 * WAGE, 13_000),
        (20 * WAGE + 1, 15_000),
        (25 * WAGE, 15_000),
    ] {
        assert_eq!(rates(base), (Some(5_000), Some(subsistence)), "{base}");
    }
}

#[test]
fn health_grows_with_the_base_from_2027() {
    const WAGE: i64 = 1_927_746;
    let co = package("co-2027").expect("the package");
    let health = |month, days, base: i64| {
        let facts = ContributionFacts {
            month,
            days,
            fees: Money::new(base * 250, Currency::COP),
            ..self::month(0)
        };
        let answer = co.contributions(&facts).expect("an answer");
        assert_eq!(pesos(answer.base.amount), base);
        assert_eq!(answer.health.source.norm, "Ley 2646 de 2026");
        (answer.health.rate, pesos(answer.health.amount))
    };
    for (base, rate, amount) in [
        (WAGE, 125_000, 241_000),
        (3 * WAGE, 125_000, 723_000),
        (3 * WAGE + 1, 130_000, 751_900),
        (4 * WAGE, 130_000, 1_002_500),
        (4 * WAGE + 1, 135_000, 1_041_000),
        (10 * WAGE, 135_000, 2_602_500),
        (10 * WAGE + 1, 140_000, 2_698_900),
        (25 * WAGE, 140_000, 6_747_200),
    ] {
        for month in [1, 12] {
            assert_eq!(health(month, 30, base), (rate, amount), "{base}");
        }
    }
    // Under a minimum wage, as only part of a month can be.
    assert_eq!(health(1, 10, 642_582), (125_000, 80_400));
    // The days do not bring a bracket closer.
    assert_eq!(health(1, 10, 6_000_000), (130_000, 780_000));
}

#[test]
fn the_reform_raises_the_fund_from_april_2027_but_for_the_transition() {
    const WAGE: i64 = 1_927_746;
    let co = package("co-2027").expect("the package");
    let funds = |month, base: i64, pension_transition| {
        let facts = ContributionFacts {
            month,
            fees: Money::new(base * 250, Currency::COP),
            pension_transition,
            ..self::month(0)
        };
        let answer = co.contributions(&facts).expect("an answer");
        assert_eq!(pesos(answer.base.amount), base);
        let pension = answer.pension.expect("a pension");
        assert_eq!(pension.rate, 160_000);
        let reformed = month > 3 && !pension_transition;
        let mut rates = [0; 2];
        let funds = [answer.solidarity_fund, answer.subsistence_fund];
        for (rate, fund) in rates.iter_mut().zip(funds.iter().flatten()) {
            *rate = fund.rate;
            let reform = fund.source.norm.starts_with("Ley 2381 de 2024");
            assert_eq!(reform, reformed, "{month}");
        }
        let reform = pension.source.norm.starts_with("Ley 2381 de 2024");
        assert_eq!(reform, reformed, "{month}");
        rates
    };
    for (base, before, after) in [
        (4 * WAGE - 1, [0, 0], [0, 0]),
        (4 * WAGE, [5_000, 5_000], [5_000, 10_000]),
        (7 * WAGE - 1, [5_000, 5_000], [5_000, 10_000]),
        (7 * WAGE, [5_000, 5_000], [5_000, 13_000]),
        (11 * WAGE - 1, [5_000, 5_000], [5_000, 13_000]),
        (11 * WAGE, [5_000, 5_000], [5_000, 20_000]),
        (16 * WAGE - 1, [5_000, 5_000], [5_000, 20_000]),
        (16 * WAGE, [5_000, 7_000], [5_000, 20_000]),
        (17 * WAGE, [5_000, 7_000], [5_000, 20_000]),
        (17 * WAGE + 1, [5_000, 9_000], [5_000, 20_000]),
        (18 * WAGE + 1, [5_000, 11_000], [5_000, 20_000]),
        (19 * WAGE - 1, [5_000, 11_000], [5_000, 20_000]),
        (19 * WAGE, [5_000, 11_000], [5_000, 23_000]),
        (20 * WAGE, [5_000, 13_000], [5_000, 23_000]),
        (20 * WAGE + 1, [5_000, 15_000], [5_000, 25_000]),
    ] {
        assert_eq!(funds(3, base, false), before, "{base}");
        assert_eq!(funds(4, base, false), after, "{base}");
        assert_eq!(funds(12, base, false), after, "{base}");
        for month in [3, 4, 12] {
            assert_eq!(funds(month, base, true), before, "{base}");
        }
    }
}

#[test]
fn before_the_reform_the_transition_changes_nothing() {
    let facts = month(100_000_000);
    let transition = ContributionFacts {
        pension_transition: true,
        ..facts.clone()
    };
    assert_eq!(answer(&transition), answer(&facts));
}

#[test]
fn whether_age_still_exempts_after_the_reform_is_not_guessed() {
    let co = package("co-2027").expect("the package");
    let asked = |month, exemption| {
        co.contributions(&ContributionFacts {
            month,
            pension_exempt: Some(exemption),
            ..self::month(4_800_000)
        })
    };
    assert!(asked(3, Exemption::Age).is_ok());
    assert!(asked(3, Exemption::Qualified).is_ok());
    for month in [4, 12] {
        assert!(asked(month, Exemption::Pensioner).is_ok());
        for exemption in [Exemption::Age, Exemption::Qualified] {
            let answer = asked(month, exemption);
            assert!(matches!(answer, Err(FiscalError::Unsettled { .. })));
        }
    }
}

#[test]
fn the_funds_do_not_start_earlier_in_part_of_a_month() {
    // A base of 6,000,000: under four minimum wages, but not under ten days of
    // them.
    let answer = answer(&ContributionFacts {
        days: 10,
        ..month(15_000_000)
    });
    assert!(answer.part_of_month.met);
    assert_eq!(answer.solidarity_fund, None);
    assert_eq!(answer.subsistence_fund, None);
}

#[test]
fn who_is_exempt_pays_neither_pension_nor_its_funds() {
    for (exemption, subtype) in [
        (Exemption::Pensioner, "2"),
        (Exemption::Age, "3"),
        (Exemption::Qualified, "4"),
    ] {
        let exempt = |fees| {
            answer(&ContributionFacts {
                pension_exempt: Some(exemption),
                ..month(fees)
            })
        };
        assert_eq!(pesos(exempt(4_800_000).total), 250_100);
        let answer = exempt(120_000_000);
        let source = answer.pension_exempt.expect("a source");
        assert!(source.article.ends_with(subtype), "{exemption:?}");
        assert_eq!(answer.pension, None);
        assert_eq!(answer.solidarity_fund, None);
        assert_eq!(answer.subsistence_fund, None);
    }
}

#[test]
fn whoever_hires_them_pays_the_risk_from_the_fourth_class() {
    let without = answer(&ContributionFacts {
        risk: None,
        ..month(4_800_000)
    });
    assert_eq!(without.risk, None);
    assert_eq!(pesos(without.total), 547_200);
    for (class, amount, by_client) in [
        (RiskClass::I, 10_100, false),
        (RiskClass::II, 20_100, false),
        (RiskClass::III, 46_800, false),
        (RiskClass::IV, 83_600, true),
        (RiskClass::V, 133_700, true),
    ] {
        let answer = answer(&ContributionFacts {
            risk: Some(class),
            ..month(4_800_000)
        });
        let risk = answer.risk.expect("a risk");
        assert_eq!(pesos(risk.contribution.amount), amount, "{class:?}");
        assert_eq!(risk.by_client.met, by_client, "{class:?}");
        let own = if by_client { 0 } else { amount };
        assert_eq!(pesos(answer.total), 547_200 + own, "{class:?}");
    }
}

const fn business(activity: Activity, income: i64, costs: Option<i64>) -> Business {
    Business {
        activity,
        income: Money::new(income * 100, Currency::COP),
        costs: match costs {
            Some(costs) => Some(Money::new(costs * 100, Currency::COP)),
            None => None,
        },
    }
}

#[test]
fn a_business_contributes_for_what_is_left_after_its_costs() {
    for (year, month, activity, income, rate, net) in [
        // The two examples of the UGPP, with the table of the Decreto 1601.
        (2026, 1, Activity::A, 9_000_000, 739_000, 2_349_000),
        (2026, 1, Activity::Capital, 5_000_000, 275_000, 3_625_000),
        (2026, 4, Activity::M, 20_000_000, 619_000, 7_620_000),
        (2026, 5, Activity::M, 20_000_000, 620_400, 7_592_000),
        (2026, 12, Activity::G, 20_000_000, 669_700, 6_606_000),
        (2027, 1, Activity::Capital, 20_000_000, 280_800, 14_384_000),
        (2027, 12, Activity::Rest, 20_000_000, 625_300, 7_494_000),
        // It was one of the rest until it had its own.
        (2026, 4, Activity::T, 20_000_000, 647_000, 7_060_000),
        (2026, 5, Activity::T, 20_000_000, 560_100, 8_798_000),
    ] {
        let co = package(&format!("co-{year}")).expect("the package");
        let facts = ContributionFacts {
            month,
            business: vec![business(activity, income, None)],
            ..self::month(0)
        };
        let answer = co.contributions(&facts).expect("an answer");
        let costs = &answer.costs[0];
        assert_eq!(costs.presumed, Some(rate), "{activity:?} {month}");
        assert_eq!(pesos(costs.net), net, "{activity:?} {month}");
        assert_eq!(pesos(costs.amount), income - net);
        let base = (net * 2 / 5).max(pesos(answer.base.minimum.amount));
        assert_eq!(pesos(answer.base.amount), base);
        let before = (year, month) < (2026, 5);
        assert_eq!(costs.source.norm == "Decreto 1601 de 2022", before);
    }
}

#[test]
fn a_business_must_contribute_from_one_minimum_wage_after_its_costs() {
    for (net, required) in [(WAGE - 1, false), (WAGE, true)] {
        let facts = ContributionFacts {
            business: vec![business(Activity::G, 10_000_000, Some(10_000_000 - net))],
            ..month(0)
        };
        assert_eq!(answer(&facts).required.met, required, "{net}");
    }
}

#[test]
fn everything_they_earn_is_one_base() {
    let facts = ContributionFacts {
        business: vec![
            business(Activity::M, 10_000_000, None),
            business(Activity::J, 6_000_000, Some(1_000_000)),
            business(Activity::G, 2_000_000, Some(9_000_000)),
        ],
        ..month(4_800_000)
    };
    let answer = answer(&facts);
    let nets: Vec<_> = answer.costs.iter().map(|costs| pesos(costs.net)).collect();
    // A loss takes nothing from the rest.
    assert_eq!(nets, [3_796_000, 5_000_000, 0]);
    assert_eq!(answer.costs[1].presumed, None);
    assert_eq!(answer.costs[1].source.article, "art. 89 inc. 2 y par. 1");
    assert_eq!(pesos(answer.base.amount), 5_438_400);
    assert_eq!(pesos(answer.health.amount), 679_800);
    let risk = answer.risk.expect("a risk");
    assert_eq!(pesos(risk.contribution.amount), 28_400);
}

#[test]
fn nobody_else_pays_the_risk_of_a_business() {
    let facts = ContributionFacts {
        business: vec![business(Activity::F, 10_000_000, Some(0))],
        risk: Some(RiskClass::V),
        ..month(0)
    };
    let answer = answer(&facts);
    let risk = answer.risk.expect("a risk");
    assert!(!risk.by_client.met);
    assert_eq!(pesos(risk.contribution.amount), 278_400);
    assert_eq!(pesos(answer.total), 1_418_400);
}

#[test]
fn what_a_business_does_not_share_with_a_contract_is_refused() {
    let both = |days, class| {
        contributions(&ContributionFacts {
            business: vec![business(Activity::M, 10_000_000, None)],
            days,
            risk: Some(class),
            ..month(4_800_000)
        })
    };
    assert!(both(30, RiskClass::III).is_ok());
    for (days, class) in [(29, RiskClass::I), (30, RiskClass::IV)] {
        assert!(matches!(both(days, class), Err(FiscalError::NotCovered(_))));
    }
}

#[test]
fn what_a_business_earns_and_spends_is_in_pesos() {
    let wrong = Money::new(1, Currency::USD);
    let one = business(Activity::M, 1_000_000, Some(1));
    for (business, name) in [
        (
            Business {
                income: wrong,
                ..one
            },
            "income",
        ),
        (
            Business {
                income: Money::new(-1, Currency::COP),
                ..one
            },
            "income",
        ),
        (
            Business {
                costs: Some(wrong),
                ..one
            },
            "costs",
        ),
        (
            Business {
                costs: Some(Money::new(-1, Currency::COP)),
                ..one
            },
            "costs",
        ),
    ] {
        let facts = ContributionFacts {
            business: vec![business],
            ..month(4_800_000)
        };
        assert_eq!(contributions(&facts), Err(FiscalError::NotPesos(name)));
    }
}

#[test]
fn what_is_not_a_month_of_work_is_refused() {
    let one = month(4_800_000);
    for number in [0, 13] {
        let facts = ContributionFacts {
            month: number,
            ..one.clone()
        };
        assert_eq!(contributions(&facts), Err(FiscalError::OutOfRange("month")));
    }
    for days in [0, 31] {
        let facts = ContributionFacts {
            days,
            ..one.clone()
        };
        assert_eq!(contributions(&facts), Err(FiscalError::OutOfRange("days")));
    }
    for fees in [Money::new(-1, Currency::COP), Money::new(1, Currency::USD)] {
        let facts = ContributionFacts {
            fees,
            ..one.clone()
        };
        assert_eq!(contributions(&facts), Err(FiscalError::NotPesos("fees")));
    }
}

proptest! {
    #[test]
    fn more_fees_never_pay_less_and_every_amount_is_in_hundreds(
        cents in 0..=i64::MAX,
        more in 0..100_000_000_i64,
        days in 1..=30_u8,
    ) {
        let facts = |cents| ContributionFacts { fees: Money::new(cents, Currency::COP), days, ..month(0) };
        let less = answer(&facts(cents));
        let answer = answer(&facts(cents.saturating_add(more)));
        prop_assert!(less.base.amount.amount_minor() <= answer.base.amount.amount_minor());
        prop_assert!(less.total.amount_minor() <= answer.total.amount_minor());
        prop_assert!(answer.base.amount.amount_minor() <= 25 * WAGE * 100);
        let risk = answer.risk.expect("a risk").contribution;
        let all = [Some(answer.health), answer.pension, answer.solidarity_fund, answer.subsistence_fund, Some(risk)];
        let amounts: Vec<_> = all.into_iter().flatten().map(|one| one.amount.amount_minor()).collect();
        prop_assert!(amounts.iter().all(|amount| amount % 10_000 == 0));
        prop_assert_eq!(amounts.iter().sum::<i64>(), answer.total.amount_minor());
    }
}
