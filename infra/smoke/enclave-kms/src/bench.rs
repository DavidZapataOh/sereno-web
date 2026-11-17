use std::time::Instant;

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use serde::{Deserialize, Serialize};

/// Time spent decrypting `records` AES-256-GCM records of `record_bytes` each.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchResult {
    pub records: u32,
    pub record_bytes: u32,
    pub decrypt_ms: f64,
}

/// Encrypts `records` records of `record_bytes` bytes under `data_key`, then
/// times only their decryption.
///
/// # Panics
/// Never in practice: the key length matches AES-256 and every record is
/// opened with the key and nonce that sealed it.
#[must_use]
pub fn bench_decrypt(data_key: &[u8; 32], records: u32, record_bytes: u32) -> BenchResult {
    let key = LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, data_key).expect("a 32-byte key is a valid AES-256 key"),
    );
    let plaintext = vec![0x5a_u8; record_bytes as usize];
    let mut sealed: Vec<Vec<u8>> = (0..records)
        .map(|index| {
            let mut record = plaintext.clone();
            key.seal_in_place_append_tag(nonce(index), Aad::empty(), &mut record)
                .expect("sealing a record in memory succeeds");
            record
        })
        .collect();

    let started = Instant::now();
    for (index, record) in (0..records).zip(sealed.iter_mut()) {
        key.open_in_place(nonce(index), Aad::empty(), record)
            .expect("a record opens with the key that sealed it");
    }
    let decrypt_ms = started.elapsed().as_secs_f64() * 1_000.0;

    BenchResult {
        records,
        record_bytes,
        decrypt_ms,
    }
}

/// Unique per record under one key, as AES-GCM requires.
fn nonce(index: u32) -> Nonce {
    let mut bytes = [0_u8; NONCE_LEN];
    bytes[NONCE_LEN - 4..].copy_from_slice(&index.to_be_bytes());
    Nonce::assume_unique_for_key(bytes)
}
