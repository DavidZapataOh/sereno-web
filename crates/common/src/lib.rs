#![deny(clippy::float_arithmetic)]

mod money;

pub use money::{Currency, Money, MoneyError, ParseCurrencyError};
