//! Temporal's development server in a container.

use temporalio_client::Client;
use testcontainers::{
    ContainerAsync, GenericImage, ImageExt as _,
    core::{IntoContainerPort as _, WaitFor},
    runners::AsyncRunner as _,
};
use worker::{codec::AesGcmCodec, temporal::connect};
use zeroize::Zeroizing;

/// The version in `crates/telemetry/tests/temporal_propagation.rs`.
const TEMPORAL_TAG: &str =
    "1.10.1@sha256:b228dadf9cdb6c7c02a1394b89dd76f827aac9760e458fce42f0899a10141225";
/// The key `tests/replay.rs` opens the recorded histories with.
const CODEC_KEY: [u8; 32] = [7; 32];

pub async fn temporal_server() -> (ContainerAsync<GenericImage>, Client) {
    let container = GenericImage::new("temporalio/temporal", TEMPORAL_TAG)
        .with_exposed_port(7233.tcp())
        .with_wait_for(WaitFor::message_on_stdout("Temporal Server:"))
        .with_cmd(["server", "start-dev", "--ip", "0.0.0.0"])
        .start()
        .await
        .expect("start temporal");
    let address = format!(
        "http://{}:{}",
        container.get_host().await.expect("host"),
        container.get_host_port_ipv4(7233).await.expect("port"),
    );
    let codec = AesGcmCodec::new(
        Zeroizing::new(CODEC_KEY),
        "sereno/test/codec-key".to_owned(),
    );
    let client = connect(&address, "default", None, codec)
        .await
        .expect("connect");
    (container, client)
}
