/// Daily allowance for one budget, in micro-USD or in messages.
///
/// A cost is allowed while the day's total plus the cost stays at or below
/// the applicable limit: reaching a limit exactly is allowed, passing it is
/// not, and a total that overflows `u64` counts as passing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Budget {
    /// Optional work stops here; essential work and deadline alerts go on.
    pub soft: u64,
    /// Essential work stops here; only deadline alerts go on.
    pub hard: u64,
}

/// Per-user daily budgets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Budgets {
    pub ai_micro_usd: Budget,
    /// Company-initiated WhatsApp utility messages.
    pub whatsapp_messages: Budget,
}

impl Budgets {
    /// AI: USD 0.05 soft / USD 0.20 hard; WhatsApp: 10 soft / 20 hard messages.
    pub const INITIAL: Self = Self {
        ai_micro_usd: Budget {
            soft: 50_000,
            hard: 200_000,
        },
        whatsapp_messages: Budget { soft: 10, hard: 20 },
    };
}

/// How much a costed operation matters to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Priority {
    /// Degrades first: stops at the soft limit.
    Optional,
    /// Stops at the hard limit.
    Essential,
    /// A tax deadline alert: never blocked by any budget.
    DeadlineAlert,
}

/// Which of a budget's two limits applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Limit {
    Soft,
    Hard,
}

impl Priority {
    /// The limit at which this priority stops, or `None` if it never stops.
    #[must_use]
    pub const fn stops_at(self) -> Option<Limit> {
        match self {
            Self::Optional => Some(Limit::Soft),
            Self::Essential => Some(Limit::Hard),
            Self::DeadlineAlert => None,
        }
    }
}

/// The spend ceiling for `priority` under `budget`; `None` means unlimited.
#[must_use]
pub const fn limit_for(budget: &Budget, priority: Priority) -> Option<u64> {
    match priority.stops_at() {
        Some(Limit::Soft) => Some(budget.soft),
        Some(Limit::Hard) => Some(budget.hard),
        None => None,
    }
}
