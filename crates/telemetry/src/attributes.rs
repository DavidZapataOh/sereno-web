//! Attribute keys owned by Sereno and the keys that must never reach telemetry.

pub const FLOW: &str = "sereno.flow";
pub const DOCUMENT_ID: &str = "sereno.document_id";
pub const USER_HASH: &str = "sereno.user_hash";

/// Personal data keys that no span, log or metric may carry.
pub const FORBIDDEN_KEYS: &[&str] = &[
    "phone",
    "email",
    "document_number",
    "amount",
    "message_text",
    "account_number",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    StatementIngest,
    WhatsappReply,
    AlertDelivery,
    LedgerPost,
}

impl Flow {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StatementIngest => "statement_ingest",
            Self::WhatsappReply => "whatsapp_reply",
            Self::AlertDelivery => "alert_delivery",
            Self::LedgerPost => "ledger_post",
        }
    }
}
