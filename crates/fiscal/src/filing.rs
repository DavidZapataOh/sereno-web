use common::{Currency, Money};
use serde::{Deserialize, Serialize};
use time::{Date, Month};

use crate::{FiscalError, Package, Source, Value};

/// The tax year of a natural person who is a tax resident of Colombia, in
/// pesos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilingFacts {
    /// All they own on December 31, without taking off what they owe.
    pub equity: Money,
    /// Gross income, before costs, commissions and withholdings, but without
    /// what came from selling fixed assets, such as a car or a home, nor from
    /// lotteries, raffles and bets (DUR 1625 de 2016, art. 1.6.1.13.2.7 par. 1).
    pub income: Money,
    pub card_spending: Money,
    /// However they were paid, the credit card included.
    pub purchases: Money,
    /// All that came into their accounts, theirs or not: loans too. DIAN leaves
    /// out a transfer between own accounts only when it is proven to be the
    /// same money (Oficio 28264 de 2019). Investments count as well.
    pub deposits: Money,
    /// Whether they were responsible for VAT on December 31.
    pub vat_responsible: bool,
    /// Whether they pay under the régimen simple for the year.
    pub simple_regime: bool,
}

/// Whether they must file an income tax return, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Filing<'a> {
    pub must_file: bool,
    /// Frees them from this return whatever else they had, but they file the
    /// yearly one of that regime instead (article 910 of the Estatuto).
    pub simple_regime: Condition<'a>,
    /// Makes them file whatever they had.
    pub vat_responsible: Condition<'a>,
    /// What the limits are counted in.
    pub uvt: Uvt<'a>,
    /// Any one of them makes them file.
    pub limits: [Limit<'a>; 5],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Condition<'a> {
    pub met: bool,
    pub source: &'a Source,
}

/// The unidad de valor tributario of the year.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Uvt<'a> {
    pub amount: Money,
    pub source: &'a Source,
}

/// What they had against what the law lets them have without filing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Limit<'a> {
    /// The parameter of the package that sets it.
    pub name: &'static str,
    pub amount: Money,
    pub uvt: u32,
    pub limit: Money,
    /// Whether having the limit itself is already too much.
    pub inclusive: bool,
    pub exceeded: bool,
    pub source: &'a Source,
}

impl Package {
    /// Whether somebody must file for the tax year of the package, by articles
    /// 592 and 594-3 of the Estatuto Tributario and article 1.6.1.13.2.7 of the
    /// DUR 1625 de 2016.
    ///
    /// It answers `filing@1`: once a receipt of it has been signed, a correction
    /// is another function.
    ///
    /// # Errors
    ///
    /// Returns an error when an amount is negative or not in pesos, or the
    /// package does not have what the law sets for the year.
    pub fn filing(&self, facts: &FilingFacts) -> Result<Filing<'_>, FiscalError> {
        let close = Date::from_calendar_date(i32::from(self.tax_year), Month::December, 31)
            .map_err(|_| FiscalError::Overflow)?;
        let limit = |name, amount: Money, inclusive| {
            if amount.currency() != Currency::COP || amount.amount_minor() < 0 {
                return Err(FiscalError::NotPesos(name));
            }
            let (uvt, source) = self.units(name, close)?;
            let limit = self.uvt(uvt, close)?;
            let (had, most) = (amount.amount_minor(), limit.amount_minor());
            Ok(Limit {
                name,
                amount,
                uvt,
                limit,
                inclusive,
                exceeded: had > most || inclusive && had == most,
                source,
            })
        };
        let condition = |name, met| {
            let source = self.rule(name, close)?;
            Ok(Condition { met, source })
        };
        let limits = [
            limit("filing_equity", facts.equity, false)?,
            limit("filing_income", facts.income, true)?,
            limit("filing_card_spending", facts.card_spending, false)?,
            limit("filing_purchases", facts.purchases, false)?,
            limit("filing_deposits", facts.deposits, false)?,
        ];
        let uvt = self.parameter("uvt", close)?;
        let Value::Pesos(value) = uvt.value else {
            return Err(self.wrong_unit("uvt"));
        };
        let exceeded = limits.iter().any(|limit| limit.exceeded);
        Ok(Filing {
            must_file: !facts.simple_regime && (facts.vat_responsible || exceeded),
            simple_regime: condition("filing_simple_regime", facts.simple_regime)?,
            vat_responsible: condition("filing_vat_responsible", facts.vat_responsible)?,
            uvt: Uvt {
                amount: Money::new(i64::from(value) * 100, Currency::COP),
                source: &uvt.source,
            },
            limits,
        })
    }
}
