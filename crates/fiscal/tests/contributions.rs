//! What a contractor pays to health, pension and occupational risks.

use common::{Currency, Money};
use fiscal::{ContributionFacts, Contributions, Exemption, FiscalError, RiskClass, package};
use proptest::prelude::*;

const WAGE: i64 = 1_750_905;

const fn month(fees: i64) -> ContributionFacts {
    ContributionFacts {
        month: 11,
        fees: Money::new(fees * 100, Currency::COP),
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
        ..facts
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
    for month in [4, 12] {
        assert!(asked(month, Exemption::Pensioner).is_ok());
        assert!(matches!(
            asked(month, Exemption::Age),
            Err(FiscalError::Unsettled { .. })
        ));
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
    for (exemption, subtype) in [(Exemption::Pensioner, "2"), (Exemption::Age, "3")] {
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

#[test]
fn what_is_not_a_month_of_work_is_refused() {
    let one = month(4_800_000);
    for number in [0, 13] {
        let facts = ContributionFacts {
            month: number,
            ..one
        };
        assert_eq!(contributions(&facts), Err(FiscalError::OutOfRange("month")));
    }
    for days in [0, 31] {
        let facts = ContributionFacts { days, ..one };
        assert_eq!(contributions(&facts), Err(FiscalError::OutOfRange("days")));
    }
    for fees in [Money::new(-1, Currency::COP), Money::new(1, Currency::USD)] {
        let facts = ContributionFacts { fees, ..one };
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
