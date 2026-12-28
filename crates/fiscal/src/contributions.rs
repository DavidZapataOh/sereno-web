use std::iter;

use common::{Currency, Money};
use serde::{Deserialize, Serialize};
use time::{Date, Month};

use crate::{Condition, FiscalError, Package, Source, Value};

/// A month of somebody paid only by contracts for their personal services. With
/// risks up to class III they add up all of them and contribute once (Resolución
/// 2388 de 2016, contributor 59).
///
/// From April 2027 most clients withhold it, each on its own contract (Ley 2646
/// de 2026, art. 161). How they coordinate is left to a decree, so what they
/// withhold may not add up to this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContributionFacts {
    /// The month they worked, from 1 to 12.
    pub month: u8,
    /// What they earned in the month with all the contracts, without VAT.
    pub fees: Money,
    /// 30, whatever the length of the month. Fewer only when they start or stop
    /// working in it under contracts of more than a month: the days of those.
    pub days: u8,
    /// The highest of their contracts of more than a month, or of any length in
    /// classes IV and V. Without one there is none to pay. More than one contract
    /// does not fit when any is in IV or V: each client pays for its own.
    pub risk: Option<RiskClass>,
    /// Why they do not contribute to pension, if they do not.
    pub pension_exempt: Option<Exemption>,
    /// Whether the pension reform leaves them under the law of before, for having
    /// 750 weeks if a woman and 900 if a man when it starts, on April 1, 2027
    /// (Ley 2381 de 2024, art. 75).
    pub pension_transition: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Exemption {
    /// They have a pension already.
    Pensioner,
    /// They never contributed to one and are 50 or older if a woman and 55 if a
    /// man.
    Age,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RiskClass {
    I,
    II,
    III,
    IV,
    V,
}

/// What they pay to health, pension and occupational risks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Contributions<'a> {
    /// Whether the law makes them. When it does not, the amounts are what they
    /// would pay if they chose to.
    pub required: Condition<'a>,
    /// Makes the minimum smaller, and measures whether they must by what they
    /// would have earned in a whole month.
    pub part_of_month: Condition<'a>,
    pub base: Base<'a>,
    pub health: Contribution<'a>,
    /// What frees them from pension and its funds.
    pub pension_exempt: Option<&'a Source>,
    pub pension: Option<Contribution<'a>>,
    /// The two accounts of the Fondo de Solidaridad Pensional. Each is rounded
    /// by itself, as the form asks.
    pub solidarity_fund: Option<Contribution<'a>>,
    pub subsistence_fund: Option<Contribution<'a>>,
    pub risk: Option<Risk<'a>>,
    /// Where the law says how all of them are rounded.
    pub rounding: &'a Source,
    /// What comes out of their pocket.
    pub total: Money,
}

/// What the contributions are a part of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Base<'a> {
    pub amount: Money,
    /// Of the fees, in millionths.
    pub rate: u32,
    pub source: &'a Source,
    pub minimum: Bound<'a>,
    pub maximum: Bound<'a>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Bound<'a> {
    pub amount: Money,
    pub source: &'a Source,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Contribution<'a> {
    /// Of the base, in millionths.
    pub rate: u32,
    pub amount: Money,
    pub source: &'a Source,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Risk<'a> {
    /// Whether whoever hires them pays it.
    pub by_client: Condition<'a>,
    pub contribution: Contribution<'a>,
}

impl RiskClass {
    const fn parameter(self) -> &'static str {
        match self {
            Self::I => "occupational_risk_1",
            Self::II => "occupational_risk_2",
            Self::III => "occupational_risk_3",
            Self::IV => "occupational_risk_4",
            Self::V => "occupational_risk_5",
        }
    }
}

impl Package {
    /// What somebody contributes for a month, by article 89 of the Ley 2277 de
    /// 2022 and article 18 of the Ley 100 de 1993.
    ///
    /// The law sets who must by what they earn in a month, and not how to measure
    /// a part of one. Here it is at the pace of a whole month, as the law does
    /// with the base. The brackets are of the base itself, whatever the days, as
    /// the law writes them.
    ///
    /// It answers `contributions@1`: once a receipt of it has been signed, a
    /// correction is another function.
    ///
    /// # Errors
    ///
    /// Returns an error when there is no such month or number of days, the fees
    /// are negative or not in pesos, or the package does not have what the law
    /// sets for the month.
    pub fn contributions(
        &self,
        facts: &ContributionFacts,
    ) -> Result<Contributions<'_>, FiscalError> {
        let on = Month::try_from(facts.month)
            .and_then(|month| Date::from_calendar_date(i32::from(self.tax_year), month, 1))
            .map_err(|_| FiscalError::OutOfRange("month"))?;
        if !(1..=30).contains(&facts.days) {
            return Err(FiscalError::OutOfRange("days"));
        }
        if facts.fees.currency() != Currency::COP || facts.fees.amount_minor() < 0 {
            return Err(FiscalError::NotPesos("fees"));
        }
        let cents = i128::from(facts.fees.amount_minor());
        let days = i128::from(facts.days);

        let (wages, duty) = self.minimum_wages("contribution_duty", on)?;
        let (least, minimum) = self.minimum_wages("contribution_base_minimum", on)?;
        let (most, maximum) = self.minimum_wages("contribution_base_maximum", on)?;
        let least = up(least * days, 30);
        let (rate, source) = self.rate("contribution_base", on)?;
        let base = up(cents * i128::from(rate), 100 * MILLION)
            .max(least)
            .min(most);

        let share = |(rate, source)| {
            let hundreds = up(base * i128::from(rate), 100 * MILLION);
            Ok(Contribution {
                rate,
                amount: pesos(hundreds * 100)?,
                source,
            })
        };
        let exempt = facts
            .pension_exempt
            .map(|exemption| {
                self.rule(
                    match exemption {
                        Exemption::Pensioner => "pension_exempt_pensioner",
                        Exemption::Age => "pension_exempt_age",
                    },
                    on,
                )
            })
            .transpose()?;
        let condition = |name, met| {
            let source = self.rule(name, on)?;
            Ok(Condition { met, source })
        };
        let risk = |class: RiskClass| {
            Ok(Risk {
                by_client: condition("occupational_risk_payer", class > RiskClass::III)?,
                contribution: share(self.rate(class.parameter(), on)?)?,
            })
        };
        let health = share(self.health(base, on)?)?;
        let [pension, solidarity_fund, subsistence_fund] = if exempt.is_some() {
            [None, None, None]
        } else {
            let [pension, solidarity, subsistence] = self.pension_law(facts.pension_transition);
            [
                Some(share(self.rate(pension, on)?)?),
                self.bracket(solidarity, base, on)?.map(share).transpose()?,
                self.bracket(subsistence, base, on)?
                    .map(share)
                    .transpose()?,
            ]
        };
        let risk = facts.risk.map(risk).transpose()?;

        let own = risk.as_ref().filter(|risk| !risk.by_client.met);
        let total = iter::once(&health)
            .chain(&pension)
            .chain(&solidarity_fund)
            .chain(&subsistence_fund)
            .chain(own.map(|risk| &risk.contribution))
            .map(|contribution| contribution.amount.amount_minor())
            .sum();
        Ok(Contributions {
            required: Condition {
                met: cents * 30 >= wages * 100 * days,
                source: duty,
            },
            part_of_month: condition("contribution_part_of_month", facts.days < 30)?,
            base: Base {
                amount: pesos(base)?,
                rate,
                source,
                minimum: Bound {
                    amount: pesos(least)?,
                    source: minimum,
                },
                maximum: Bound {
                    amount: pesos(most)?,
                    source: maximum,
                },
            },
            health,
            pension_exempt: exempt,
            pension,
            solidarity_fund,
            subsistence_fund,
            risk,
            rounding: self.rule("contribution_rounding", on)?,
            total: Money::new(total, Currency::COP),
        })
    }

    /// The parameters of pension and its two funds. Only the years of the reform
    /// have two laws.
    fn pension_law(&self, transition: bool) -> [&'static str; 3] {
        const TRANSITION: [&str; 3] = [
            "pension_transition",
            "solidarity_fund_transition",
            "subsistence_fund_transition",
        ];
        if transition
            && TRANSITION
                .iter()
                .any(|name| self.parameters.contains_key(*name))
        {
            TRANSITION
        } else {
            ["pension", "solidarity_fund", "subsistence_fund"]
        }
    }

    /// One rate for every base until 2026, and since then one for each bracket.
    fn health(&self, base: i128, on: Date) -> Result<(u32, &Source), FiscalError> {
        if let Value::Rate(_) = self.parameter("health", on)?.value {
            return self.rate("health", on);
        }
        self.bracket("health", base, on)?
            .ok_or_else(|| self.wrong_unit("health"))
    }

    /// In pesos, a figure the law gives in minimum wages.
    fn minimum_wages(&self, name: &str, on: Date) -> Result<(i128, &Source), FiscalError> {
        let parameter = self.parameter(name, on)?;
        let Value::MinimumWages(wages) = parameter.value else {
            return Err(self.wrong_unit(name));
        };
        let wage = self.minimum_wage(on)?;
        Ok((i128::from(wages) * wage, &parameter.source))
    }

    fn minimum_wage(&self, on: Date) -> Result<i128, FiscalError> {
        match self.parameter("minimum_wage", on)?.value {
            Value::Pesos(wage) => Ok(i128::from(wage)),
            _ => Err(self.wrong_unit("minimum_wage")),
        }
    }

    fn rate(&self, name: &str, on: Date) -> Result<(u32, &Source), FiscalError> {
        let parameter = self.parameter(name, on)?;
        match parameter.value {
            Value::Rate(rate) => Ok((rate, &parameter.source)),
            _ => Err(self.wrong_unit(name)),
        }
    }

    /// The rate for the whole of a base in pesos, if it reaches any.
    fn bracket(
        &self,
        name: &str,
        base: i128,
        on: Date,
    ) -> Result<Option<(u32, &Source)>, FiscalError> {
        let parameter = self.parameter(name, on)?;
        let Value::Brackets(brackets) = &parameter.value else {
            return Err(self.wrong_unit(name));
        };
        let wage = self.minimum_wage(on)?;
        let reached = brackets.iter().rfind(|bracket| {
            let from = i128::from(bracket.minimum_wages) * wage;
            base > from || bracket.inclusive && base == from
        });
        Ok(reached.map(|bracket| (bracket.rate, &parameter.source)))
    }
}

const MILLION: i128 = 1_000_000;

/// The division of two amounts that are not negative, rounded up.
const fn up(amount: i128, by: i128) -> i128 {
    (amount + by - 1) / by
}

fn pesos(amount: i128) -> Result<Money, FiscalError> {
    i64::try_from(amount * 100)
        .map(|cents| Money::new(cents, Currency::COP))
        .map_err(|_| FiscalError::Overflow)
}
