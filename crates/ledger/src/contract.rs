use common::Currency;
use time::Date;

use crate::{BusinessId, ContractId, DateRange, UnknownValue, text_enum::text_enum};

text_enum! {
    ContractStatus {
        Active = "active",
        Suspended = "suspended",
        Ended = "ended",
    }
}

text_enum! {
    /// The withholding rule the contracting party applies to each payment.
    WithholdingProfile {
        Fees = "fees",
        Services = "services",
        /// Estatuto Tributario, article 383.
        Art383 = "art_383",
        None = "none",
    }
}

/// Occupational risk class (ARL), I to V.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ArlRiskClass {
    I = 1,
    II,
    III,
    IV,
    V,
}

impl TryFrom<i16> for ArlRiskClass {
    type Error = UnknownValue;

    fn try_from(class: i16) -> Result<Self, Self::Error> {
        Ok(match class {
            1 => Self::I,
            2 => Self::II,
            3 => Self::III,
            4 => Self::IV,
            5 => Self::V,
            _ => return Err(UnknownValue("ArlRiskClass")),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contract {
    pub id: ContractId,
    pub business_id: BusinessId,
    pub start_on: Date,
    pub end_on: Date,
    pub status: ContractStatus,
}

/// What a contract pays while it is in force. An amendment (otrosí) is a new
/// term, never an edit of the old one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractTerm {
    pub valid_during: DateRange,
    pub currency: Currency,
    pub monthly_value_minor: i64,
    pub total_value_minor: Option<i64>,
    pub withholding_profile: WithholdingProfile,
    pub arl_risk_class: ArlRiskClass,
}
