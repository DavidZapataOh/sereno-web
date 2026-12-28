//! What the law says about taxes, computed without a clock, a network or a
//! fraction that is not exact: the same question always has the same answer.

#![deny(clippy::float_arithmetic)]

mod filing;
mod package;
mod receipt;
mod uvt;

use std::sync::LazyLock;

use serde::Serialize;
use sha2::{Digest as _, Sha256};
use time::Date;

pub use filing::{Condition, Filing, FilingFacts, Limit};
pub use package::{Package, PackageError, Parameter, Source, Value};
pub use receipt::{Answer, Question, Receipt, ReplayError, Schema};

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
    #[error("{package} does not give {name} in the unit it is used in")]
    WrongUnit { package: String, name: String },
    #[error("{0} is not an amount of pesos")]
    NotPesos(&'static str),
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
    PACKAGES
        .iter()
        .rfind(|package| package.id == id)
        .ok_or_else(|| FiscalError::UnknownPackage(id.to_owned()))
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
            _ => Err(self.wrong_unit(name)),
        }
    }

    fn wrong_unit(&self, name: &str) -> FiscalError {
        FiscalError::WrongUnit {
            package: self.id.clone(),
            name: name.to_owned(),
        }
    }

    /// SHA-256 of the package in canonical JSON (RFC 8785): anyone can compute
    /// it again from what is published.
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
