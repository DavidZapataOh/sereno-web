//! Per-user daily cost limits for paid external services.
//!
//! Money is counted in integer micro-USD so limits compare exactly.

mod day;
mod guard;
mod policy;

pub use day::{BudgetDay, budget_day};
pub use guard::{CostGuard, CostGuardError, Reservation};
pub use policy::{Budget, Budgets, Limit, Priority, limit_for};

/// Identifier of the AI model a cost is billed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ModelId(pub &'static str);

/// WhatsApp Business message template category, which sets Meta's price.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TemplateCategory {
    Utility,
    Marketing,
    Authentication,
}

/// A paid operation counted against a user's daily budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CostKind {
    AiTokens { model: ModelId },
    WhatsAppBusinessInitiated { category: TemplateCategory },
}

impl CostKind {
    /// Stable code of the budget this cost draws from; equal to the `kind` metric label.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::AiTokens { .. } => "ai",
            Self::WhatsAppBusinessInitiated { .. } => "whatsapp",
        }
    }
}
