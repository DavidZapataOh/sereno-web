use aws_lc_rs::cipher::{
    AES_256, AES_CBC_IV_LEN, DecryptionContext, PaddedBlockDecryptingKey, UnboundCipherKey,
};
use aws_lc_rs::iv::FixedLength;
use aws_lc_rs::rsa::{OAEP_SHA256_MGF1SHA256, OaepPrivateDecryptingKey, PrivateDecryptingKey};
use cms::content_info::ContentInfo;
use cms::enveloped_data::{EnvelopedData, RecipientInfo};
use const_oid::db::{rfc5911, rfc5912};
use der::Decode;
use der::asn1::OctetString;
use zeroize::Zeroizing;

use crate::SmokeError;

/// Decrypts the data key KMS returns in `CiphertextForRecipient`: a CMS
/// `EnvelopedData` (RFC 5652) whose content-encryption key is wrapped with
/// RSAES-OAEP-SHA-256 under the enclave's public key and whose content is
/// encrypted with AES-256-CBC.
/// <https://docs.aws.amazon.com/kms/latest/APIReference/API_GenerateDataKey.html#KMS-GenerateDataKey-response-CiphertextForRecipient>
///
/// # Errors
/// [`SmokeError::Envelope`] if `cms` is not that structure, [`SmokeError::Crypto`]
/// if `key` is not the recipient or the content does not decrypt to 32 bytes.
pub fn decrypt_ciphertext_for_recipient(
    cms: &[u8],
    key: &PrivateDecryptingKey,
) -> Result<Zeroizing<[u8; 32]>, SmokeError> {
    let content_info = ContentInfo::from_der(cms).map_err(envelope_error)?;
    if content_info.content_type != rfc5911::ID_ENVELOPED_DATA {
        return Err(SmokeError::Envelope(format!(
            "content type {} is not enveloped-data",
            content_info.content_type
        )));
    }
    let enveloped: EnvelopedData = content_info.content.decode_as().map_err(envelope_error)?;

    let wrapped_key = enveloped
        .recip_infos
        .0
        .iter()
        .find_map(|recipient| match recipient {
            RecipientInfo::Ktri(ktri) if ktri.key_enc_alg.oid == rfc5912::ID_RSAES_OAEP => {
                Some(ktri.enc_key.as_bytes())
            }
            _ => None,
        })
        .ok_or_else(|| SmokeError::Envelope("no RSAES-OAEP recipient".to_owned()))?;

    let oaep = OaepPrivateDecryptingKey::new(key.clone())?;
    let mut content_key = Zeroizing::new(vec![0_u8; oaep.min_output_size()]);
    let content_key = oaep.decrypt(&OAEP_SHA256_MGF1SHA256, wrapped_key, &mut content_key, None)?;

    let content = &enveloped.encrypted_content;
    if content.content_enc_alg.oid != rfc5911::ID_AES_256_CBC {
        return Err(SmokeError::Envelope(format!(
            "content encryption {} is not AES-256-CBC",
            content.content_enc_alg.oid
        )));
    }
    let iv: [u8; AES_CBC_IV_LEN] = content
        .content_enc_alg
        .parameters
        .as_ref()
        .ok_or_else(|| SmokeError::Envelope("missing AES-CBC IV".to_owned()))?
        .decode_as::<OctetString>()
        .map_err(envelope_error)?
        .as_bytes()
        .try_into()
        .map_err(|_| SmokeError::Envelope("AES-CBC IV is not 16 bytes".to_owned()))?;
    let mut plaintext = Zeroizing::new(
        content
            .encrypted_content
            .as_ref()
            .ok_or_else(|| SmokeError::Envelope("missing encrypted content".to_owned()))?
            .as_bytes()
            .to_vec(),
    );

    let decrypting =
        PaddedBlockDecryptingKey::cbc_pkcs7(UnboundCipherKey::new(&AES_256, content_key)?)?;
    let data_key = decrypting.decrypt(
        &mut plaintext,
        DecryptionContext::Iv128(FixedLength::from(iv)),
    )?;
    let data_key: [u8; 32] = (&*data_key).try_into().map_err(|_| SmokeError::Crypto)?;
    Ok(Zeroizing::new(data_key))
}

fn envelope_error(error: der::Error) -> SmokeError {
    SmokeError::Envelope(error.to_string())
}
