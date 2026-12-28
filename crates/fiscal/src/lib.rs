//! What the law says about taxes, computed without a clock, a network or a
//! fraction that is not exact: the same question always has the same answer.

#![deny(clippy::float_arithmetic)]

mod contributions;
mod filing;
mod package;
mod receipt;
mod signature;
mod uvt;

use std::sync::LazyLock;

use serde::Serialize;
use sha2::{Digest as _, Sha256};
use time::Date;

pub use contributions::{
    Base, Bound, Business, Contribution, ContributionFacts, Contributions, Costs, Exemption, Risk,
    RiskClass,
};
pub use filing::{
    Condition, Filing, Filing2, FilingFacts, FilingFacts2, Known, Limit, TaxableIncome, Uvt,
    Verdict,
};
pub use package::{Activity, Bracket, Package, PackageError, Parameter, Source, Value};
pub use receipt::{Answer, Question, Receipt, ReplayError, Schema};
pub use signature::{PublicKey, SignatureError, SignedReceipt};

static PACKAGES: LazyLock<Vec<Package>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/packages.json")))
        .expect("build.rs wrote them")
});

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum FiscalError {
    #[error("there is no package {0}")]
    UnknownPackage(String),
    #[error("{package} has no parameter {name}")]
    UnknownParameter { package: String, name: String },
    /// Not published yet, or no longer the law. No other day's value stands in
    /// for it.
    #[error("{package} has no {name} for {on}")]
    NotInForce {
        package: String,
        name: String,
        on: Date,
    },
    #[error("the law does not settle {name} for {on}")]
    Unsettled { name: String, on: Date },
    #[error("{package} does not give {name} in the unit it is used in")]
    WrongUnit { package: String, name: String },
    #[error("{0} is not an amount of pesos")]
    NotPesos(&'static str),
    #[error("there is no such number of {0}")]
    OutOfRange(&'static str),
    /// What the law settles and no rule here computes yet.
    #[error("{0} is not covered")]
    NotCovered(&'static str),
    #[error("the amount is too large")]
    Overflow,
}

/// Every revision of every package, by id and from the oldest.
#[must_use]
pub fn packages() -> &'static [Package] {
    &PACKAGES
}

/// The newest revision of a package.
///
/// # Errors
///
/// Returns [`FiscalError::UnknownPackage`] when there is none with that id.
pub fn package(id: &str) -> Result<&'static Package, FiscalError> {
    newest(&PACKAGES, id).ok_or_else(|| FiscalError::UnknownPackage(id.to_owned()))
}

fn newest<'a>(packages: &'a [Package], id: &str) -> Option<&'a Package> {
    let revisions = packages.iter().filter(|package| package.id == id);
    revisions.max_by_key(|package| package.revision)
}

impl Package {
    /// What the parameter is worth on a day, and the norm that says so.
    ///
    /// # Errors
    ///
    /// Returns an error when the package does not have it, or not for that day.
    pub fn parameter(&self, name: &str, on: Date) -> Result<&Parameter, FiscalError> {
        let values = self
            .parameters
            .get(name)
            .ok_or_else(|| FiscalError::UnknownParameter {
                package: self.id.clone(),
                name: name.to_owned(),
            })?;
        values
            .iter()
            .find(|value| (value.from..=value.to).contains(&on))
            .ok_or_else(|| FiscalError::NotInForce {
                package: self.id.clone(),
                name: name.to_owned(),
                on,
            })
    }

    /// Where the law says something that has no figure.
    fn rule(&self, name: &str, on: Date) -> Result<&Source, FiscalError> {
        match self.parameter(name, on)? {
            Parameter {
                value: Value::Rule,
                source,
                ..
            } => Ok(source),
            Parameter {
                value: Value::Unsettled,
                ..
            } => Err(FiscalError::Unsettled {
                name: name.to_owned(),
                on,
            }),
            _ => Err(self.wrong_unit(name)),
        }
    }

    fn wrong_unit(&self, name: &str) -> FiscalError {
        FiscalError::WrongUnit {
            package: self.id.clone(),
            name: name.to_owned(),
        }
    }

    /// The package in canonical JSON (RFC 8785), as it is published.
    ///
    /// # Panics
    ///
    /// Never: a package is only text, whole numbers and dates.
    #[must_use]
    pub fn canonical(&self) -> String {
        serde_json_canonicalizer::to_string(self).expect("it is plain JSON")
    }

    /// SHA-256 of [`Self::canonical`]: anyone can compute it again from what is
    /// published.
    ///
    /// # Panics
    ///
    /// Never: a package is only text, whole numbers and dates.
    #[must_use]
    pub fn hash(&self) -> [u8; 32] {
        sha256(self)
    }
}

/// Of the canonical JSON (RFC 8785) of what only has text, whole numbers and
/// dates.
fn sha256(value: &impl Serialize) -> [u8; 32] {
    let canonical = serde_json_canonicalizer::to_vec(value).expect("it is plain JSON");
    Sha256::digest(canonical).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_revision_is_the_highest_number() {
        let revision = |revision| Package {
            revision,
            ..PACKAGES[0].clone()
        };
        let packages = [revision(2), revision(10), revision(1)];
        let found = newest(&packages, &PACKAGES[0].id).map(|package| package.revision);
        assert_eq!(found, Some(10));
        assert_eq!(newest(&packages, "co-1999"), None);
    }
}
