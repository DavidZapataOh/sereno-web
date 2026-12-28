use common::{Currency, Money};
use time::Date;

use crate::{FiscalError, Package, Source, Value};

impl Package {
    /// A figure the law gives in UVT, in pesos of that day, rounded as article
    /// 868 of the Estatuto Tributario orders: to the nearest peso up to 100, to
    /// the nearest hundred up to 10,000 and to the nearest thousand above. The
    /// article does not say where a half goes; here it goes up.
    /// <http://www.secretariasenado.gov.co/senado/basedoc/estatuto_tributario_pr035.html#868>
    ///
    /// # Errors
    ///
    /// Returns an error when the UVT of that day is not known or the amount is
    /// too large.
    pub fn uvt(&self, units: u32, on: Date) -> Result<Money, FiscalError> {
        let Value::Pesos(uvt) = self.parameter("uvt", on)?.value else {
            return Err(self.wrong_unit("uvt"));
        };
        let exact = i64::from(units)
            .checked_mul(i64::from(uvt))
            .ok_or(FiscalError::Overflow)?;
        let step = match exact {
            ..=100 => 1,
            101..=10_000 => 100,
            _ => 1_000,
        };
        (exact / step + i64::from(exact % step * 2 >= step))
            .checked_mul(step * 100)
            .map(|cents| Money::new(cents, Currency::COP))
            .ok_or(FiscalError::Overflow)
    }

    /// A figure the law gives in UVT, and where.
    pub(crate) fn units(&self, name: &str, on: Date) -> Result<(u32, &Source), FiscalError> {
        let parameter = self.parameter(name, on)?;
        let Value::Uvt(units) = parameter.value else {
            return Err(self.wrong_unit(name));
        };
        Ok((units, &parameter.source))
    }
}
