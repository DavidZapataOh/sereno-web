use std::fmt;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Identifier of a Sereno user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct UserId(Uuid);

impl UserId {
    #[must_use]
    pub const fn new(id: Uuid) -> Self {
        Self(id)
    }

    #[must_use]
    pub const fn as_uuid(&self) -> &Uuid {
        &self.0
    }
}

impl fmt::Display for UserId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "01934f5e-0000-7000-8000-000000000001";

    #[test]
    fn displays_and_serializes_as_a_plain_uuid_string() {
        let id = UserId::new(Uuid::parse_str(TEXT).expect("valid uuid"));
        assert_eq!(id.to_string(), TEXT);
        assert_eq!(
            serde_json::to_string(&id).expect("serialize"),
            format!("\"{TEXT}\"")
        );
        assert_eq!(
            serde_json::from_str::<UserId>(&format!("\"{TEXT}\"")).expect("deserialize"),
            id
        );
    }
}
