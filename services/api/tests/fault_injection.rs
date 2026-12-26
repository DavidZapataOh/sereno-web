//! The drill build, as the host runs it: `FAULT_5XX_RATIO` from the unit's
//! environment.
#![cfg(feature = "fault-injection")]

use std::{
    io::{Read as _, Write as _},
    net::{TcpListener, TcpStream},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn api(ratio: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_api"));
    command
        .env("FAULT_5XX_RATIO", ratio)
        .env("DATABASE_URL", "postgres://sereno@127.0.0.1:1/sereno")
        .env("SERENO_ENV", "staging")
        .env_remove("TELEMETRY_USER_HASH_KEY_SECRET_ID");
    command
}

/// `GET /healthz` over TCP, retried while the server is still starting.
fn healthz(port: u16) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) {
            stream
                .write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("send request");
            let mut response = String::new();
            stream.read_to_string(&mut response).expect("read response");
            return response;
        }
        assert!(Instant::now() < deadline, "the api did not start");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn every_request_fails_at_ratio_1() {
    let port = TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("free port")
        .port();
    let mut api = api("1")
        .env("PORT", port.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start the api");
    let response = healthz(port);
    api.kill().expect("stop the api");
    api.wait().expect("reap the api");

    assert!(
        response.starts_with("HTTP/1.1 500 Internal Server Error\r\n"),
        "{response:?}"
    );
}

/// Runs the api until it exits on its own (at most 10 s) and returns whether
/// it succeeded and what it wrote to stderr.
fn exit_of(mut command: Command) -> (bool, String) {
    let mut api = command
        .env("PORT", "0")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the api");
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = api.try_wait().expect("poll the api") {
            break status;
        }
        if Instant::now() > deadline {
            api.kill().expect("stop the api");
            panic!("the api kept running");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut stderr = String::new();
    api.stderr
        .take()
        .expect("piped stderr")
        .read_to_string(&mut stderr)
        .expect("read stderr");
    (status.success(), stderr)
}

#[test]
fn an_invalid_ratio_stops_the_api() {
    let (success, stderr) = exit_of(api("0,05"));
    assert!(!success);
    assert!(
        stderr
            .lines()
            .any(|line| line == "FAULT_5XX_RATIO must be a number from 0 to 1"),
        "{stderr}"
    );
}

/// Even a drill build injects faults only where `SERENO_ENV` says local or
/// staging, exactly: production, a misspelling of it, or no value refuses.
#[test]
fn fault_injection_is_refused_outside_local_and_staging() {
    for env in [Some("prod"), Some("Prod"), Some("prod "), None] {
        let mut command = api("0.05");
        match env {
            Some(env) => command.env("SERENO_ENV", env),
            None => command.env_remove("SERENO_ENV"),
        };
        let (success, stderr) = exit_of(command);
        assert!(!success, "{env:?}");
        assert!(
            stderr.lines().any(|line| line
                == "FAULT_5XX_RATIO is allowed only when SERENO_ENV is local or staging"),
            "{env:?}: {stderr}"
        );
    }
}
