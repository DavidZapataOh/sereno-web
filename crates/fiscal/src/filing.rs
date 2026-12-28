use common::{Currency, Money};
use time::Date;

use crate::{FiscalError, Package, Source};

/// A year of somebody who lives in Colombia, in pesos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilingFacts {
    /// All they own on December 31, without taking off what they owe.
    pub equity: Money,
    /// All they earned, before costs, commissions and withholdings.
    pub income: Money,
    pub card_spending: Money,
    /// However they were paid, the credit card included.
    pub purchases: Money,
    /// All that came into their accounts, theirs or not, and investments.
    pub deposits: Money,
    pub vat_responsible: bool,
}

/// Whether they must file an income tax return, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filing<'a> {
    /// One limit reached is enough, and so is being responsible for VAT.
    pub must_file: bool,
    pub limits: [Limit<'a>; 5],
}

/// What they had against what the law lets them have without filing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limit<'a> {
    /// The parameter of the package that sets it.
    pub name: &'static str,
    pub amount: Money,
    pub uvt: u32,
    pub limit: Money,
    pub reached: bool,
    pub source: &'a Source,
}

impl Package {
    /// Whether somebody must file for the tax year of the package, by articles
    /// 592 and 594-3 of the Estatuto Tributario.
    ///
    /// # Errors
    ///
    /// Returns an error when an amount is negative or not in pesos, or the
    /// package does not have what the law sets for the year.
    pub fn filing(&self, facts: &FilingFacts) -> Result<Filing<'_>, FiscalError> {
        let close = Date::from_ordinal_date(i32::from(self.tax_year) + 1, 1)
            .ok()
            .and_then(Date::previous_day)
            .ok_or(FiscalError::Overflow)?;
        let limit = |name, amount: Money, reached: fn(&i64, &i64) -> bool| {
            if amount.currency() != Currency::COP || amount.amount_minor() < 0 {
                return Err(FiscalError::NotPesos(name));
            }
            let (uvt, source) = self.units(name, close)?;
            let limit = self.uvt(uvt, close)?;
            Ok(Limit {
                name,
                amount,
                uvt,
                limit,
                reached: reached(&amount.amount_minor(), &limit.amount_minor()),
                source,
            })
        };
        // Income has to be under its limit; the others may be right at it.
        let limits = [
            limit("filing_equity", facts.equity, i64::gt)?,
            limit("filing_income", facts.income, i64::ge)?,
            limit("filing_card_spending", facts.card_spending, i64::gt)?,
            limit("filing_purchases", facts.purchases, i64::gt)?,
            limit("filing_deposits", facts.deposits, i64::gt)?,
        ];
        Ok(Filing {
            must_file: facts.vat_responsible || limits.iter().any(|limit| limit.reached),
            limits,
        })
    }
}
