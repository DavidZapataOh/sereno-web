use std::sync::Arc;

use aws_sdk_kms::error::ProvideErrorMetadata;
use aws_sdk_kms::operation::RequestId;
use aws_sdk_kms::primitives::Blob;
use aws_sdk_kms::types::{DataKeySpec, KeyEncryptionMechanism, RecipientInfo};
use aws_smithy_runtime_api::client::http::{
    HttpConnector, HttpConnectorFuture, SharedHttpClient, SharedHttpConnector, http_client_fn,
};
use aws_smithy_runtime_api::client::orchestrator::{HttpRequest, HttpResponse};
use aws_smithy_runtime_api::client::result::ConnectorError;
use aws_smithy_types::body::SdkBody;
use hyper::header::{HOST, HeaderValue};
use hyper::http::uri::{PathAndQuery, Uri};
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use tokio_rustls::TlsConnector;
use tokio_vsock::{VsockAddr, VsockStream};

use crate::SmokeError;
use crate::protocol::HOST_CID;

/// A data key released to the enclave: `ciphertext_for_recipient` is readable
/// only with the private key bound in the attestation document.
pub struct DataKeyForRecipient {
    pub ciphertext_blob: Vec<u8>,
    pub ciphertext_for_recipient: Vec<u8>,
    pub request_id: Option<String>,
}

/// Calls `GenerateDataKey` with the attestation document as `Recipient`.
/// <https://docs.aws.amazon.com/kms/latest/developerguide/services-nitro-enclaves.html>
pub(crate) async fn request_data_key(
    kms: &aws_sdk_kms::Client,
    key_id: &str,
    attestation_doc: Vec<u8>,
) -> Result<DataKeyForRecipient, SmokeError> {
    let recipient = RecipientInfo::builder()
        .key_encryption_algorithm(KeyEncryptionMechanism::RsaesOaepSha256)
        .attestation_document(Blob::new(attestation_doc))
        .build();
    let output = kms
        .generate_data_key()
        .key_id(key_id)
        .key_spec(DataKeySpec::Aes256)
        .recipient(recipient)
        .send()
        .await
        .map_err(|error| SmokeError::Kms {
            code: error.code().map(str::to_owned),
            message: error.message().map(str::to_owned),
            request_id: error.request_id().map(str::to_owned),
        })?;
    let missing = |field: &str| SmokeError::Kms {
        code: None,
        message: Some(format!("response without {field}")),
        request_id: output.request_id().map(str::to_owned),
    };
    Ok(DataKeyForRecipient {
        ciphertext_blob: output
            .ciphertext_blob()
            .ok_or_else(|| missing("CiphertextBlob"))?
            .clone()
            .into_inner(),
        ciphertext_for_recipient: output
            .ciphertext_for_recipient()
            .ok_or_else(|| missing("CiphertextForRecipient"))?
            .clone()
            .into_inner(),
        request_id: output.request_id().map(str::to_owned),
    })
}

/// HTTP client for the AWS SDK that reaches `server_name` through the
/// parent's `vsock-proxy` on `HOST_CID:port`; TLS ends inside the enclave, so
/// the parent only relays ciphertext.
/// <https://docs.aws.amazon.com/sdk-for-rust/latest/dg/http.html>
pub(crate) fn vsock_http_client(port: u32, server_name: &str) -> SharedHttpClient {
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let mut tls = ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("the aws-lc-rs provider supports the default TLS versions")
    .with_root_certificates(roots)
    .with_no_client_auth();
    tls.alpn_protocols = vec![b"http/1.1".to_vec()];

    let connector = SharedHttpConnector::new(VsockConnector {
        port,
        server_name: server_name.to_owned(),
        tls: TlsConnector::from(Arc::new(tls)),
    });
    http_client_fn(move |_, _| connector.clone())
}

#[derive(Clone)]
struct VsockConnector {
    port: u32,
    server_name: String,
    tls: TlsConnector,
}

impl std::fmt::Debug for VsockConnector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VsockConnector")
            .field("port", &self.port)
            .field("server_name", &self.server_name)
            .finish_non_exhaustive()
    }
}

impl HttpConnector for VsockConnector {
    fn call(&self, request: HttpRequest) -> HttpConnectorFuture {
        let connector = self.clone();
        HttpConnectorFuture::new(async move { connector.send(request).await })
    }
}

impl VsockConnector {
    async fn send(self, request: HttpRequest) -> Result<HttpResponse, ConnectorError> {
        let mut request = request
            .try_into_http1x()
            .map_err(|error| ConnectorError::user(error.into()))?;
        // `hyper::client::conn` sends the URI as given and adds no `Host`,
        // unlike the pooled client the SDK uses by default.
        if let Some(authority) = request.uri().authority() {
            let host = HeaderValue::from_str(authority.as_str())
                .map_err(|error| ConnectorError::user(error.into()))?;
            request.headers_mut().entry(HOST).or_insert(host);
        }
        let origin_form = request
            .uri()
            .path_and_query()
            .cloned()
            .unwrap_or_else(|| PathAndQuery::from_static("/"));
        *request.uri_mut() = Uri::from(origin_form);

        let server_name = ServerName::try_from(self.server_name)
            .map_err(|error| ConnectorError::user(error.into()))?;
        let stream = VsockStream::connect(VsockAddr::new(HOST_CID, self.port))
            .await
            .map_err(|error| ConnectorError::io(error.into()))?;
        let stream = self
            .tls
            .connect(server_name, stream)
            .await
            .map_err(|error| ConnectorError::io(error.into()))?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .map_err(|error| ConnectorError::io(error.into()))?;
        tokio::spawn(connection);

        let response = sender
            .send_request(request)
            .await
            .map_err(|error| ConnectorError::io(error.into()))?;
        HttpResponse::try_from(response.map(SdkBody::from_body_1_x))
            .map_err(|error| ConnectorError::other(error.into(), None))
    }
}
