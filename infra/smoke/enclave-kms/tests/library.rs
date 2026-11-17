use aws_lc_rs::cipher::{AES_256, PaddedBlockEncryptingKey, UnboundCipherKey};
use aws_lc_rs::rsa::{
    KeySize, OAEP_SHA256_MGF1SHA256, OaepPublicEncryptingKey, PrivateDecryptingKey,
};
use cms::content_info::{CmsVersion, ContentInfo};
use cms::enveloped_data::{
    EncryptedContentInfo, EnvelopedData, KeyTransRecipientInfo, RecipientIdentifier, RecipientInfo,
    RecipientInfos,
};
use const_oid::db::{rfc5911, rfc5912};
use der::asn1::{OctetString, SetOfVec};
use der::{Any, Decode, Encode};
use smoke_enclave_kms::SmokeError;
use smoke_enclave_kms::bench::{BenchResult, bench_decrypt, median_and_p95};
use smoke_enclave_kms::outcome::{Outcome, SmokeReport, classify_kms_error};
use smoke_enclave_kms::protocol::{
    EnclaveRequest, TransferredCredentials, decode_frame, encode_frame,
};
use smoke_enclave_kms::recipient::{
    EnvelopedKey, decrypt_ciphertext_for_recipient, parse_enveloped_data,
};
use spki::AlgorithmIdentifierOwned;
use x509_cert::ext::pkix::SubjectKeyIdentifier;
use zeroize::Zeroizing;

mod aws_vectors;

/// DER of `RSAES-OAEP-params` with SHA-256 and MGF1-SHA-256 (RFC 8017 A.2.1).
const OAEP_SHA256_PARAMS: &str = "302fa00f300d06096086480165030402010500a11c301a06092a864886f70d010108300d06096086480165030402010500";

fn credentials() -> TransferredCredentials {
    TransferredCredentials {
        access_key_id: "ASIAEXAMPLE".to_owned(),
        secret_access_key: Zeroizing::new("SECRET-ACCESS-KEY".to_owned()),
        session_token: Zeroizing::new("TOKEN-VALUE".to_owned()),
    }
}

#[expect(clippy::unwrap_used, reason = "fixture built from constants")]
fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

/// Builds a CMS `EnvelopedData` the way KMS shapes `CiphertextForRecipient`:
/// one RSAES-OAEP-SHA-256 recipient and AES-256-CBC content.
#[expect(clippy::unwrap_used, reason = "fixture built from constants")]
fn envelope_for(key: &PrivateDecryptingKey, plaintext: &[u8]) -> Vec<u8> {
    let content_key = [5_u8; 32];
    let encrypting =
        PaddedBlockEncryptingKey::cbc_pkcs7(UnboundCipherKey::new(&AES_256, &content_key).unwrap())
            .unwrap();
    let mut encrypted_content = plaintext.to_vec();
    let context = encrypting.encrypt(&mut encrypted_content).unwrap();
    let iv: &[u8] = (&context).try_into().unwrap();

    let oaep = OaepPublicEncryptingKey::new(key.public_key()).unwrap();
    let mut wrapped_key = vec![0; oaep.ciphertext_size()];
    let wrapped_key = oaep
        .encrypt(
            &OAEP_SHA256_MGF1SHA256,
            &content_key,
            &mut wrapped_key,
            None,
        )
        .unwrap();

    let recipient = KeyTransRecipientInfo {
        version: CmsVersion::V2,
        rid: RecipientIdentifier::SubjectKeyIdentifier(SubjectKeyIdentifier(
            OctetString::new(vec![1; 20]).unwrap(),
        )),
        key_enc_alg: AlgorithmIdentifierOwned {
            oid: rfc5912::ID_RSAES_OAEP,
            parameters: Some(Any::from_der(&hex(OAEP_SHA256_PARAMS)).unwrap()),
        },
        enc_key: OctetString::new(wrapped_key.to_vec()).unwrap(),
    };
    let enveloped = EnvelopedData {
        version: CmsVersion::V2,
        originator_info: None,
        recip_infos: RecipientInfos(
            SetOfVec::try_from(vec![RecipientInfo::Ktri(recipient)]).unwrap(),
        ),
        encrypted_content: EncryptedContentInfo {
            content_type: rfc5911::ID_DATA,
            content_enc_alg: AlgorithmIdentifierOwned {
                oid: rfc5911::ID_AES_256_CBC,
                parameters: Some(
                    Any::encode_from(&OctetString::new(iv.to_vec()).unwrap()).unwrap(),
                ),
            },
            encrypted_content: Some(OctetString::new(encrypted_content).unwrap()),
        },
        unprotected_attrs: None,
    };
    ContentInfo {
        content_type: rfc5911::ID_ENVELOPED_DATA,
        content: Any::encode_from(&enveloped).unwrap(),
    }
    .to_der()
    .unwrap()
}

#[test]
fn frame_round_trips_request_and_report() {
    let request = EnclaveRequest {
        region: "us-east-1".to_owned(),
        key_id: "arn:aws:kms:us-east-1:111122223333:key/example".to_owned(),
        credentials: credentials(),
        bench_records: 10_000,
    };
    let frame = encode_frame(&request).unwrap();
    assert_eq!(
        decode_frame::<EnclaveRequest>(&frame).unwrap(),
        (request, frame.len())
    );

    let report = SmokeReport {
        outcome: Outcome::AccessDenied {
            kms_message: "denied".to_owned(),
        },
        kms_request_id: Some("request-id".to_owned()),
        kms_elapsed_ms: 42,
        // Fixed values: JSON does not round-trip every f64 bit for bit.
        bench: Some(BenchResult {
            records: 10,
            record_bytes: 256,
            iterations: 3,
            median_ms: 1.5,
            p95_ms: 2.25,
        }),
    };
    let frame = encode_frame(&report).unwrap();
    assert_eq!(
        decode_frame::<SmokeReport>(&frame).unwrap(),
        (report, frame.len())
    );
}

#[test]
fn decode_frame_rejects_truncated_length_prefix() {
    assert!(matches!(
        decode_frame::<SmokeReport>(&[0, 0]),
        Err(SmokeError::Frame(_))
    ));
}

#[test]
fn classify_access_denied() {
    assert!(matches!(
        classify_kms_error(Some("AccessDeniedException"), Some("m")),
        Outcome::AccessDenied { .. }
    ));
}

#[test]
fn classify_other_error_is_failed() {
    assert!(matches!(
        classify_kms_error(Some("ThrottlingException"), None),
        Outcome::Failed { .. }
    ));
}

#[test]
fn bench_decrypt_reports_requested_shape() {
    let result = bench_decrypt(&[7; 32], 100, 256, 5);
    assert_eq!(
        (result.records, result.record_bytes, result.iterations),
        (100, 256, 5)
    );
    assert!(result.median_ms > 0.0 && result.median_ms <= result.p95_ms);
}

#[test]
fn median_and_p95_use_midpoint_and_nearest_rank() {
    let samples: Vec<f64> = (1..=30).rev().map(f64::from).collect();
    assert_eq!(median_and_p95(&samples), (15.5, 29.0));
    assert_eq!(median_and_p95(&[3.0, 1.0, 2.0]), (2.0, 3.0));
}

#[test]
fn transferred_credentials_debug_redacts_secrets() {
    let rendered = format!("{:?}", credentials());
    assert!(!rendered.contains("SECRET") && !rendered.contains("TOKEN"));
}

#[test]
fn decrypts_cms_enveloped_key_for_recipient() {
    let key = PrivateDecryptingKey::generate(KeySize::Rsa2048).unwrap();
    let cms = envelope_for(&key, &[9; 32]);
    assert_eq!(
        *decrypt_ciphertext_for_recipient(&cms, &key).unwrap(),
        [9; 32]
    );
}

#[test]
fn rejects_cms_for_other_recipient() {
    let key = PrivateDecryptingKey::generate(KeySize::Rsa2048).unwrap();
    let other = PrivateDecryptingKey::generate(KeySize::Rsa2048).unwrap();
    let cms_for_other_key = envelope_for(&other, &[9; 32]);
    assert!(decrypt_ciphertext_for_recipient(&cms_for_other_key, &key).is_err());
}

#[expect(clippy::unwrap_used, reason = "fixture built from constants")]
fn expected(encrypted_key: &str, iv: &str, ciphertext: &str) -> EnvelopedKey {
    EnvelopedKey {
        encrypted_key: hex(encrypted_key),
        iv: hex(iv).try_into().unwrap(),
        ciphertext: hex(ciphertext),
    }
}

#[test]
fn parses_kms_ber_enveloped_data_with_chunked_content() {
    assert_eq!(
        parse_enveloped_data(&hex(aws_vectors::INPUT_BER)).unwrap(),
        expected(
            aws_vectors::ENCRYPTED_KEY_OUT,
            aws_vectors::IV_OUT,
            aws_vectors::CIPHERTEXT_OUT
        )
    );
}

#[test]
fn parses_kms_ber_enveloped_data_with_implicit_content() {
    assert_eq!(
        parse_enveloped_data(&hex(aws_vectors::INPUT_BER_W_CTX)).unwrap(),
        expected(
            aws_vectors::ENCRYPTED_KEY_OUT_W_CTX,
            aws_vectors::IV_OUT_W_CTX,
            aws_vectors::CIPHERTEXT_OUT_W_CTX
        )
    );
}

#[test]
fn rejects_every_truncation_of_kms_ber() {
    let input = hex(aws_vectors::INPUT_BER);
    for length in 0..input.len() {
        assert!(
            parse_enveloped_data(&input[..length]).is_err(),
            "prefix of {length} bytes"
        );
    }
}
