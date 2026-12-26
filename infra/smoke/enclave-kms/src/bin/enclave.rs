//! Runs inside the Nitro Enclave: receives the request from the parent over
//! vsock, attempts the attested key release and answers with the report.

#[cfg(target_os = "linux")]
#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    use std::time::Duration;

    use smoke_enclave_kms::enclave;
    use smoke_enclave_kms::protocol::{
        CONTROL_PORT, EnclaveRequest, HOST_CID, read_frame, write_frame,
    };
    use tokio_vsock::{VsockAddr, VsockStream};

    const CONNECT_ATTEMPTS: u32 = 60;

    // The enclave may boot before the parent listens.
    let mut stream = None;
    for _ in 0..CONNECT_ATTEMPTS {
        match VsockStream::connect(VsockAddr::new(HOST_CID, CONTROL_PORT)).await {
            Ok(connected) => {
                stream = Some(connected);
                break;
            }
            Err(_) => tokio::time::sleep(Duration::from_secs(1)).await,
        }
    }
    let Some(mut stream) = stream else {
        eprintln!("cannot reach the parent on vsock port {CONTROL_PORT}");
        return std::process::ExitCode::FAILURE;
    };

    let request: EnclaveRequest = match read_frame(&mut stream).await {
        Ok(request) => request,
        Err(error) => {
            eprintln!("cannot read the request: {error}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let report = enclave::run(&request).await;
    drop(request);
    if let Err(error) = write_frame(&mut stream, &report).await {
        eprintln!("cannot send the report: {error}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("the enclave binary runs only inside a Linux Nitro Enclave");
    std::process::ExitCode::FAILURE
}
