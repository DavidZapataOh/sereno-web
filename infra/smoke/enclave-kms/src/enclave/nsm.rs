use aws_nitro_enclaves_nsm_api::api::{Request, Response};
use aws_nitro_enclaves_nsm_api::driver::nsm_process_request;
use serde_bytes::ByteBuf;

use crate::SmokeError;

/// Asks the Nitro Secure Module for an attestation document that binds
/// `public_key` (DER `SubjectPublicKeyInfo`), as KMS `Recipient` requires.
/// <https://docs.aws.amazon.com/enclaves/latest/user/set-up-attestation.html>
pub(crate) fn attestation_document(nsm_fd: i32, public_key: &[u8]) -> Result<Vec<u8>, SmokeError> {
    let request = Request::Attestation {
        public_key: Some(ByteBuf::from(public_key)),
        user_data: None,
        nonce: None,
    };
    match nsm_process_request(nsm_fd, request) {
        Response::Attestation { document } => Ok(document),
        Response::Error(code) => Err(SmokeError::Nsm(format!("{code:?}"))),
        other => Err(SmokeError::Nsm(format!("unexpected response {other:?}"))),
    }
}
