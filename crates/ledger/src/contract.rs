use common::Currency;
use time::Date;

use crate::{BusinessId, ContractId, UnknownValue, text_enum::text_enum};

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
    /// Its last day; `None` while it has no end.
    pub end_on: Option<Date>,
    pub status: ContractStatus,
}

/// What a contract pays from a day until its next term or its end. An
/// amendment (otrosí) is a new term.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractTerm {
    pub valid_from: Date,
    pub currency: Currency,
    /// `None` when it is paid by deliverable.
    pub monthly_value_minor: Option<i64>,
    pub total_value_minor: Option<i64>,
    pub withholding_profile: WithholdingProfile,
    /// `None` without an occupational risk insurer.
    pub arl_risk_class: Option<ArlRiskClass>,
}
