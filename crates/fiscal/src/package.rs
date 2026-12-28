//! The figures the law sets for a tax year, each with the norm that says so.
//! `build.rs` compiles this file too, to refuse a malformed package.

use std::{collections::BTreeMap, iter};

use serde::{Deserialize, Serialize};
use time::{Date, serde::format_description};

// In so many words: how `time` writes a day by itself depends on what other
// crates ask of it, and the hash of a package cannot.
format_description!(day, Date, "[year]-[month]-[day]");

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    /// The country and the tax year: `co-2026`.
    pub id: String,
    /// What was published stays as it was, so that its receipts can be checked.
    /// Whatever changes later, even a date of the sources, is another revision.
    pub revision: u16,
    pub tax_year: u16,
    /// By name, each with its values in order of date and one for every day of
    /// the year.
    pub parameters: BTreeMap<String, Vec<Parameter>>,
}

/// What a parameter was worth between two days, both included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub value: Value,
    #[serde(with = "day")]
    pub from: Date,
    #[serde(with = "day")]
    pub to: Date,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Value {
    Pesos(u32),
    /// What the law gives in UVT.
    Uvt(u32),
    /// What the law gives in monthly minimum wages.
    MinimumWages(u32),
    /// A part of something, in millionths: 12.5 % is 125,000.
    Rate(u32),
    /// A rate that grows with the base. It is that of the last one reached, on
    /// all of the base.
    Brackets(Vec<Bracket>),
    /// A part of the income of each activity, in millionths. One that is not here
    /// has that of the rest.
    ByActivity(BTreeMap<Activity, u32>),
    /// What the law says without a figure.
    Rule,
    /// What the law changed without saying yet how it is from then on. Asking
    /// for it is an error, never a guess.
    Unsettled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bracket {
    /// Where it starts.
    pub minimum_wages: u32,
    /// Whether that amount itself is in it, or still in the one before.
    pub inclusive: bool,
    /// In millionths.
    pub rate: u32,
}

/// The sections of the CIIU, revision 4 for Colombia, and what the law adds to
/// them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Activity {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    /// What is in no section.
    #[serde(rename = "rest")]
    Rest,
    /// What capital yields, as rents and interests.
    #[serde(rename = "capital")]
    Capital,
}

/// Where the law says it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub norm: String,
    pub article: String,
    pub url: String,
    #[serde(with = "day")]
    pub published: Date,
    /// When somebody last read it there.
    #[serde(with = "day")]
    pub consulted: Date,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum PackageError {
    #[error("the id {id} is not a country and the tax year {tax_year}")]
    Id { id: String, tax_year: u16 },
    #[error("the package has no parameters")]
    Empty,
    #[error("{0} has no values")]
    NoValues(String),
    #[error("{0} is worth nothing")]
    Zero(String),
    #[error("{0} is more than the whole")]
    MoreThanWhole(String),
    #[error("{0} has brackets out of order")]
    Unordered(String),
    #[error("{0} says nothing of the activities it does not name")]
    NoRest(String),
    #[error("{0} ends before it starts")]
    Backwards(String),
    #[error("{0} does not have one value for each day of the tax year")]
    Days(String),
    #[error("{0} does not say where the law sets it")]
    NoSource(String),
    #[error("{0} was read before it was published")]
    ReadTooEarly(String),
}

impl Package {
    /// # Errors
    ///
    /// Returns the first thing that is wrong with the package.
    pub fn check(&self) -> Result<(), PackageError> {
        let country = self.id.strip_suffix(&format!("-{}", self.tax_year));
        if !country.is_some_and(|c| c.len() == 2 && c.bytes().all(|b| b.is_ascii_lowercase())) {
            return Err(PackageError::Id {
                id: self.id.clone(),
                tax_year: self.tax_year,
            });
        }
        if self.parameters.is_empty() {
            return Err(PackageError::Empty);
        }
        for (name, values) in &self.parameters {
            if values.is_empty() {
                return Err(PackageError::NoValues(name.clone()));
            }
            for value in values {
                value.check(name)?;
            }
            let year = i32::from(self.tax_year);
            let starts = values.iter().map(|value| Some(value.from));
            let ends = values.iter().map(|value| value.to.next_day());
            let first = Date::from_ordinal_date(year, 1).ok();
            let after = Date::from_ordinal_date(year + 1, 1).ok();
            if !iter::once(first).chain(ends).eq(starts.chain([after])) {
                return Err(PackageError::Days(name.clone()));
            }
        }
        Ok(())
    }
}

impl Value {
    fn error(&self) -> Option<fn(String) -> PackageError> {
        let (rates, ordered) = match self {
            Self::Pesos(0) | Self::Uvt(0) | Self::MinimumWages(0) => {
                return Some(PackageError::Zero);
            }
            Self::Pesos(_)
            | Self::Uvt(_)
            | Self::MinimumWages(_)
            | Self::Rule
            | Self::Unsettled => return None,
            Self::ByActivity(rates) if !rates.contains_key(&Activity::Rest) => {
                return Some(PackageError::NoRest);
            }
            Self::ByActivity(rates) => (rates.values().copied().collect(), true),
            Self::Rate(rate) => (vec![*rate], true),
            Self::Brackets(brackets) => (
                brackets.iter().map(|bracket| bracket.rate).collect(),
                brackets.is_sorted_by(|a, b| a.minimum_wages < b.minimum_wages),
            ),
        };
        if rates.is_empty() || rates.contains(&0) {
            Some(PackageError::Zero)
        } else if rates.iter().any(|rate| *rate > 1_000_000) {
            Some(PackageError::MoreThanWhole)
        } else if ordered {
            None
        } else {
            Some(PackageError::Unordered)
        }
    }
}

impl Parameter {
    fn check(&self, name: &str) -> Result<(), PackageError> {
        let Source {
            norm,
            article,
            url,
            published,
            consulted,
        } = &self.source;
        let error = if let Some(error) = self.value.error() {
            error
        } else if self.from > self.to {
            PackageError::Backwards
        } else if norm.trim().is_empty()
            || article.trim().is_empty()
            || !(url.starts_with("https://") || url.starts_with("http://"))
        {
            PackageError::NoSource
        } else if published > consulted {
            PackageError::ReadTooEarly
        } else {
            return Ok(());
        };
        Err(error(name.to_owned()))
    }
}
