use time::Date;

use crate::{BusinessId, text_enum::text_enum};

text_enum! {
    BusinessKind {
        Retail = "retail",
        ProfessionalServices = "professional_services",
        /// Work under a public-sector services contract (contrato de prestación de servicios).
        OpsContracting = "ops_contracting",
        FreelanceForeign = "freelance_foreign",
        Other = "other",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Business {
    pub id: BusinessId,
    pub kind: BusinessKind,
    /// Economic activity code in DANE's CIIU classification.
    pub ciiu: Option<String>,
    pub issues_e_invoices: bool,
    pub archived_on: Option<Date>,
}
