use cost_guard::{
    Budget, Budgets, CostKind, Limit, ModelId, Priority, TemplateCategory, limit_for,
};

#[test]
fn priority_selects_limit() {
    let b = Budget { soft: 5, hard: 10 };
    assert_eq!(
        (
            limit_for(&b, Priority::Optional),
            limit_for(&b, Priority::Essential),
            limit_for(&b, Priority::DeadlineAlert)
        ),
        (Some(5), Some(10), None)
    );
}

#[test]
fn priority_names_the_limit_it_stops_at() {
    assert_eq!(
        (
            Priority::Optional.stops_at(),
            Priority::Essential.stops_at(),
            Priority::DeadlineAlert.stops_at()
        ),
        (Some(Limit::Soft), Some(Limit::Hard), None)
    );
}

#[test]
fn initial_budgets_match_spec() {
    assert_eq!(
        Budgets::INITIAL,
        Budgets {
            ai_micro_usd: Budget {
                soft: 50_000,
                hard: 200_000
            },
            whatsapp_messages: Budget { soft: 10, hard: 20 },
        }
    );
}

#[test]
fn cost_kind_code_matches_the_metric_label() {
    assert_eq!(
        CostKind::AiTokens {
            model: ModelId("claude-haiku")
        }
        .code(),
        "ai"
    );
    assert_eq!(
        CostKind::WhatsAppBusinessInitiated {
            category: TemplateCategory::Utility
        }
        .code(),
        "whatsapp"
    );
}
