use aws_lc_rs::cipher::{
    AES_256, AES_CBC_IV_LEN, DecryptionContext, PaddedBlockDecryptingKey, UnboundCipherKey,
};
use aws_lc_rs::iv::FixedLength;
use aws_lc_rs::rsa::{OAEP_SHA256_MGF1SHA256, OaepPrivateDecryptingKey, PrivateDecryptingKey};
use zeroize::Zeroizing;

use crate::SmokeError;

const SEQUENCE: u8 = 0x30;
const SET: u8 = 0x31;
const INTEGER: u8 = 0x02;
const OBJECT_IDENTIFIER: u8 = 0x06;
const OCTET_STRING: u8 = 0x04;
const CONSTRUCTED: u8 = 0x20;
const CONTEXT_0: u8 = 0x80;
const CONTEXT_0_CONSTRUCTED: u8 = 0xa0;

/// OID contents: id-envelopedData 1.2.840.113549.1.7.3 (RFC 5652).
const ID_ENVELOPED_DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x03];
/// id-data 1.2.840.113549.1.7.1 (RFC 5652).
const ID_DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x01];
/// id-RSAES-OAEP 1.2.840.113549.1.1.7 (RFC 8017).
const ID_RSAES_OAEP: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x07];
/// id-aes256-CBC 2.16.840.1.101.3.4.1.42 (RFC 3565).
const ID_AES_256_CBC: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x01, 0x2a];

const MAX_DEPTH: usize = 16;

/// The parts of a KMS `CiphertextForRecipient` needed to recover the data key.
#[derive(Debug, PartialEq, Eq)]
pub struct EnvelopedKey {
    /// Content-encryption key wrapped with RSAES-OAEP-SHA-256.
    pub encrypted_key: Vec<u8>,
    /// AES-256-CBC initialization vector.
    pub iv: [u8; AES_CBC_IV_LEN],
    /// Data key encrypted with AES-256-CBC, chunks already joined.
    pub ciphertext: Vec<u8>,
}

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
    let enveloped = parse_enveloped_data(cms)?;

    let oaep = OaepPrivateDecryptingKey::new(key.clone())?;
    let mut content_key = Zeroizing::new(vec![0_u8; oaep.min_output_size()]);
    let content_key = oaep.decrypt(
        &OAEP_SHA256_MGF1SHA256,
        &enveloped.encrypted_key,
        &mut content_key,
        None,
    )?;

    let mut plaintext = Zeroizing::new(enveloped.ciphertext);
    let decrypting =
        PaddedBlockDecryptingKey::cbc_pkcs7(UnboundCipherKey::new(&AES_256, content_key)?)?;
    let data_key = decrypting.decrypt(
        &mut plaintext,
        DecryptionContext::Iv128(FixedLength::from(enveloped.iv)),
    )?;
    let data_key: [u8; 32] = (&*data_key).try_into().map_err(|_| SmokeError::Crypto)?;
    Ok(Zeroizing::new(data_key))
}

/// Extracts the wrapped key, IV and ciphertext from a BER-encoded CMS
/// `EnvelopedData`. KMS emits indefinite lengths and chunked constructed
/// strings, so DER-only decoders reject it; this mirrors
/// `aws_cms_parse_enveloped_data` in aws-nitro-enclaves-sdk-c (`source/cms.c`).
///
/// # Errors
/// [`SmokeError::Envelope`] if `cms` is not an enveloped-data with an
/// RSAES-OAEP recipient and AES-256-CBC content.
pub fn parse_enveloped_data(cms: &[u8]) -> Result<EnvelopedKey, SmokeError> {
    let (content_info, rest) = Element::parse(cms, 0)?;
    if !rest.is_empty() {
        return Err(envelope("trailing bytes after ContentInfo"));
    }
    let [content_type, content] = content_info.children(SEQUENCE)? else {
        return Err(envelope("ContentInfo is not contentType and content"));
    };
    content_type.expect_oid(ID_ENVELOPED_DATA, "content type is not enveloped-data")?;
    let [enveloped] = content.children(CONTEXT_0_CONSTRUCTED)? else {
        return Err(envelope("content is not one explicit [0] element"));
    };

    let mut fields = enveloped.children(SEQUENCE)?.iter();
    fields
        .next()
        .ok_or_else(|| envelope("missing version"))?
        .primitive(INTEGER)?;
    let mut field = fields.next();
    if field.is_some_and(|f| f.tag == CONTEXT_0_CONSTRUCTED) {
        field = fields.next();
    }
    let recipients = field
        .ok_or_else(|| envelope("missing recipientInfos"))?
        .children(SET)?;
    let encrypted_content_info = fields
        .next()
        .ok_or_else(|| envelope("missing encryptedContentInfo"))?
        .children(SEQUENCE)?;

    let encrypted_key = recipients
        .iter()
        .find_map(|recipient| oaep_encrypted_key(recipient).transpose())
        .ok_or_else(|| envelope("no RSAES-OAEP KeyTransRecipientInfo"))??;

    let [content_type, algorithm, content, ..] = encrypted_content_info else {
        return Err(envelope("encryptedContentInfo without encryptedContent"));
    };
    content_type.expect_oid(ID_DATA, "encrypted content type is not data")?;
    let [algorithm_id, iv] = algorithm.children(SEQUENCE)? else {
        return Err(envelope("content encryption algorithm without IV"));
    };
    algorithm_id.expect_oid(ID_AES_256_CBC, "content encryption is not AES-256-CBC")?;
    let iv = iv
        .octet_string()?
        .try_into()
        .map_err(|_| envelope("AES-CBC IV is not 16 bytes"))?;
    if content.tag & !CONSTRUCTED != CONTEXT_0 {
        return Err(envelope(
            "encryptedContent is not [0] IMPLICIT OCTET STRING",
        ));
    }

    Ok(EnvelopedKey {
        encrypted_key,
        iv,
        ciphertext: content.octets()?,
    })
}

/// The `encryptedKey` of a `KeyTransRecipientInfo` using RSAES-OAEP, or
/// `None` for any other recipient.
fn oaep_encrypted_key(recipient: &Element<'_>) -> Result<Option<Vec<u8>>, SmokeError> {
    if recipient.tag != SEQUENCE {
        return Ok(None);
    }
    let [_version, _rid, algorithm, encrypted_key] = recipient.children(SEQUENCE)? else {
        return Ok(None);
    };
    let Some(algorithm_id) = algorithm.children(SEQUENCE)?.first() else {
        return Ok(None);
    };
    if algorithm_id.primitive(OBJECT_IDENTIFIER)? != ID_RSAES_OAEP {
        return Ok(None);
    }
    encrypted_key.octet_string().map(Some)
}

/// One BER element (X.690): low tag numbers only, definite or indefinite length.
struct Element<'a> {
    tag: u8,
    body: Body<'a>,
}

enum Body<'a> {
    Primitive(&'a [u8]),
    Constructed(Vec<Element<'a>>),
}

impl<'a> Element<'a> {
    fn parse(input: &'a [u8], depth: usize) -> Result<(Self, &'a [u8]), SmokeError> {
        if depth > MAX_DEPTH {
            return Err(envelope("nesting too deep"));
        }
        let (&tag, input) = input
            .split_first()
            .ok_or_else(|| envelope("truncated tag"))?;
        if tag & 0x1f == 0x1f {
            return Err(envelope(
                "high tag numbers are not used by CMS EnvelopedData",
            ));
        }
        let constructed = tag & CONSTRUCTED != 0;
        let (&first, mut input) = input
            .split_first()
            .ok_or_else(|| envelope("truncated length"))?;

        if first == 0x80 {
            if !constructed {
                return Err(envelope("indefinite length on a primitive element"));
            }
            let mut children = Vec::new();
            loop {
                if let Some(rest) = input.strip_prefix(&[0, 0]) {
                    return Ok((
                        Self {
                            tag,
                            body: Body::Constructed(children),
                        },
                        rest,
                    ));
                }
                let (child, rest) = Self::parse(input, depth + 1)?;
                children.push(child);
                input = rest;
            }
        }

        let length = if first & 0x80 == 0 {
            usize::from(first)
        } else {
            let count = usize::from(first & 0x7f);
            if count > 4 || input.len() < count {
                return Err(envelope("unsupported or truncated length"));
            }
            let (bytes, rest) = input.split_at(count);
            input = rest;
            bytes
                .iter()
                .fold(0_usize, |length, byte| (length << 8) | usize::from(*byte))
        };
        if input.len() < length {
            return Err(envelope("element longer than its input"));
        }
        let (mut content, rest) = input.split_at(length);
        let body = if constructed {
            let mut children = Vec::new();
            while !content.is_empty() {
                let (child, remaining) = Self::parse(content, depth + 1)?;
                children.push(child);
                content = remaining;
            }
            Body::Constructed(children)
        } else {
            Body::Primitive(content)
        };
        Ok((Self { tag, body }, rest))
    }

    fn children(&self, tag: u8) -> Result<&[Self], SmokeError> {
        match &self.body {
            Body::Constructed(children) if self.tag == tag => Ok(children),
            _ => Err(envelope(&format!(
                "expected constructed tag {tag:#04x}, found {:#04x}",
                self.tag
            ))),
        }
    }

    fn primitive(&self, tag: u8) -> Result<&'a [u8], SmokeError> {
        match self.body {
            Body::Primitive(content) if self.tag == tag => Ok(content),
            _ => Err(envelope(&format!(
                "expected primitive tag {tag:#04x}, found {:#04x}",
                self.tag
            ))),
        }
    }

    fn expect_oid(&self, oid: &[u8], message: &str) -> Result<(), SmokeError> {
        if self.primitive(OBJECT_IDENTIFIER)? == oid {
            Ok(())
        } else {
            Err(envelope(message))
        }
    }

    fn octet_string(&self) -> Result<Vec<u8>, SmokeError> {
        if self.tag & !CONSTRUCTED == OCTET_STRING {
            self.octets()
        } else {
            Err(envelope("expected an OCTET STRING"))
        }
    }

    /// Contents of an OCTET STRING under any tag (implicit tagging), joining
    /// the chunks of a constructed encoding.
    fn octets(&self) -> Result<Vec<u8>, SmokeError> {
        match &self.body {
            Body::Primitive(content) => Ok(content.to_vec()),
            Body::Constructed(chunks) => {
                let mut joined = Vec::new();
                for chunk in chunks {
                    if chunk.tag & !CONSTRUCTED != OCTET_STRING {
                        return Err(envelope("constructed string chunk is not an OCTET STRING"));
                    }
                    joined.extend(chunk.octets()?);
                }
                Ok(joined)
            }
        }
    }
}

fn envelope(message: &str) -> SmokeError {
    SmokeError::Envelope(message.to_owned())
}
