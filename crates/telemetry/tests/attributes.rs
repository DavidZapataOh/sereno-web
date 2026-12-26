use common::UserId;
use secrecy::SecretBox;
use telemetry::UserHasher;
use telemetry::attributes::{DOCUMENT_ID, FLOW, FORBIDDEN_KEYS, Flow, USER_HASH};
use uuid::Uuid;

fn key(byte: u8) -> SecretBox<[u8; 32]> {
    SecretBox::new(Box::new([byte; 32]))
}

fn user_id() -> UserId {
    UserId::new(Uuid::from_u128(0x01934f5e_0000_7000_8000_000000000001))
}

#[test]
fn user_hash_is_stable_keyed_and_not_the_id() {
    let id = user_id();
    let (a, b) = (UserHasher::new(key(1)), UserHasher::new(key(2)));
    assert_eq!(a.hash(id), a.hash(id));
    assert_ne!(a.hash(id), b.hash(id));
    let hash = a.hash(id);
    assert_eq!(hash.len(), 64);
    assert!(
        hash.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    );
    assert!(!hash.contains(&id.as_uuid().simple().to_string()));
}

#[test]
fn user_hash_matches_hmac_sha256_reference_vector() {
    // HMAC-SHA256(key = 32 x 0x01, msg = b"sereno/user-id\0" + the 16 UUID bytes),
    // computed with openssl and with Python's hmac.
    let hash = UserHasher::new(key(1)).hash(user_id());
    assert_eq!(hash, include_str!("fixtures/user-hash-vector.txt").trim());
}

#[test]
fn user_hash_distinguishes_users() {
    let hasher = UserHasher::new(key(1));
    let other = UserId::new(Uuid::from_u128(0x01934f5e_0000_7000_8000_000000000002));
    assert_ne!(hasher.hash(user_id()), hasher.hash(other));
}

#[test]
fn hasher_debug_does_not_reveal_the_key() {
    let debug = format!("{:?}", UserHasher::new(key(0x41)));
    assert!(!debug.contains("65") && !debug.contains("41") && !debug.contains("AAAA"));
}

#[test]
fn flow_names_are_stable() {
    assert_eq!(Flow::StatementIngest.as_str(), "statement_ingest");
    assert_eq!(Flow::WhatsappReply.as_str(), "whatsapp_reply");
    assert_eq!(Flow::AlertDelivery.as_str(), "alert_delivery");
    assert_eq!(Flow::LedgerPost.as_str(), "ledger_post");
}

#[test]
fn attribute_keys_are_namespaced_and_pii_keys_forbidden() {
    assert_eq!(
        (FLOW, DOCUMENT_ID, USER_HASH),
        ("sereno.flow", "sereno.document_id", "sereno.user_hash")
    );
    assert_eq!(
        FORBIDDEN_KEYS,
        [
            "phone",
            "email",
            "document_number",
            "amount",
            "message_text",
            "account_number"
        ]
    );
    for own in [FLOW, DOCUMENT_ID, USER_HASH] {
        assert!(own.starts_with("sereno."));
        assert!(!FORBIDDEN_KEYS.contains(&own));
    }
}

#[test]
fn provider_id_hash_is_stable_keyed_and_not_the_id() {
    let id = "wamid.HBgMNTczMDAxMjM0NTY3FQIAEhgg";
    let (a, b) = (UserHasher::new(key(1)), UserHasher::new(key(2)));
    assert_eq!(a.hash_provider_id(id), a.hash_provider_id(id));
    assert_ne!(a.hash_provider_id(id), b.hash_provider_id(id));
    assert_ne!(a.hash_provider_id(id), a.hash_provider_id("wamid.other"));
    // Reference: Python `hmac.new(bytes([1] * 32), b"sereno/provider-message-id\0" + id.encode(),
    // hashlib.sha256).hexdigest()`.
    assert_eq!(
        a.hash_provider_id(id),
        "78780a4b21b00458d813cd918e2de014052bdc89436189eda699bb41fb170eb9"
    );
    assert!(!a.hash_provider_id(id).contains("HBgM"));
}

#[test]
fn user_and_provider_hashes_are_domain_separated() {
    let bytes = *b"0123456789abcdef";
    let hasher = UserHasher::new(key(1));
    assert_ne!(
        hasher.hash(UserId::new(Uuid::from_bytes(bytes))),
        hasher.hash_provider_id("0123456789abcdef")
    );
}
