use std::time::Instant;

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use serde::{Deserialize, Serialize};

/// Repetitions of the decryption pass; one millisecond-scale run is noise.
pub const ITERATIONS: u32 = 30;

/// Time spent decrypting `records` AES-256-GCM records of `record_bytes` each,
/// summarized over `iterations` passes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchResult {
    pub records: u32,
    pub record_bytes: u32,
    pub iterations: u32,
    pub median_ms: f64,
    pub p95_ms: f64,
}

/// Encrypts `records` records of `record_bytes` bytes under `data_key`, then
/// times only their decryption, `iterations` times.
///
/// # Panics
/// If `iterations` is zero. Otherwise never in practice: the key length matches
/// AES-256 and every record is opened with the key and nonce that sealed it.
#[must_use]
pub fn bench_decrypt(
    data_key: &[u8; 32],
    records: u32,
    record_bytes: u32,
    iterations: u32,
) -> BenchResult {
    assert!(iterations > 0, "at least one iteration");
    let key = LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, data_key).expect("a 32-byte key is a valid AES-256 key"),
    );
    let plaintext = vec![0x5a_u8; record_bytes as usize];
    let sealed: Vec<Vec<u8>> = (0..records)
        .map(|index| {
            let mut record = plaintext.clone();
            key.seal_in_place_append_tag(nonce(index), Aad::empty(), &mut record)
                .expect("sealing a record in memory succeeds");
            record
        })
        .collect();

    let samples: Vec<f64> = (0..iterations)
        .map(|_| {
            // Opening decrypts in place, so each pass starts from a fresh copy made off the clock.
            let mut pass = sealed.clone();
            let started = Instant::now();
            for (index, record) in (0..records).zip(pass.iter_mut()) {
                key.open_in_place(nonce(index), Aad::empty(), record)
                    .expect("a record opens with the key that sealed it");
            }
            started.elapsed().as_secs_f64() * 1_000.0
        })
        .collect();
    let (median_ms, p95_ms) = median_and_p95(&samples);

    BenchResult {
        records,
        record_bytes,
        iterations,
        median_ms,
        p95_ms,
    }
}

/// Median (midpoint of the two central values when the count is even) and
/// nearest-rank 95th percentile of `samples`.
///
/// # Panics
/// If `samples` is empty.
#[must_use]
pub fn median_and_p95(samples: &[f64]) -> (f64, f64) {
    assert!(!samples.is_empty(), "at least one sample");
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    let median = if n.is_multiple_of(2) {
        f64::midpoint(sorted[n / 2 - 1], sorted[n / 2])
    } else {
        sorted[n / 2]
    };
    // Nearest rank: ceil(0.95 * n), 1-based.
    let rank = (n * 95).div_ceil(100);
    (median, sorted[rank - 1])
}

/// Unique per record under one key, as AES-GCM requires.
fn nonce(index: u32) -> Nonce {
    let mut bytes = [0_u8; NONCE_LEN];
    bytes[NONCE_LEN - 4..].copy_from_slice(&index.to_be_bytes());
    Nonce::assume_unique_for_key(bytes)
}
