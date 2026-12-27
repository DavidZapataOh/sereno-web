//! This build must still replay the runs recorded from the builds it
//! replaces. A run that changes on purpose is recorded beside the old ones:
//! `RECORD_HISTORIES=1 cargo nextest run -p worker --test temporal`.
//! <https://docs.temporal.io/workflow-definition#deterministic-constraints>

use std::{fs, path::Path};

use temporalio_client::WorkflowHistory;
use temporalio_common::data_converters::{
    DataConverter, DefaultFailureConverter, PayloadConverter,
};
use temporalio_sdk::workflow_replayer::{WorkflowReplayer, WorkflowReplayerOptions};
use worker::{codec::AesGcmCodec, official_rates::OfficialRates};
use zeroize::Zeroizing;

fn replayer() -> WorkflowReplayer {
    // The key `tests/temporal.rs` records with.
    let codec = AesGcmCodec::new(Zeroizing::new([7; 32]), "sereno/test/codec-key".to_owned());
    let options = WorkflowReplayerOptions::new()
        .data_converter(DataConverter::new(
            PayloadConverter::default(),
            DefaultFailureConverter::new(true),
            codec,
        ))
        .register_workflow::<OfficialRates>()
        .expect("register")
        .build();
    WorkflowReplayer::new(options).expect("replayer")
}

fn histories() -> Vec<(String, String)> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/temporal-histories");
    fs::read_dir(directory)
        .expect("histories")
        .map(|entry| {
            let path = entry.expect("entry").path();
            let json = fs::read_to_string(&path).expect("read");
            (path.display().to_string(), json)
        })
        .collect()
}

#[tokio::test]
async fn every_recorded_run_replays() {
    let histories = histories();
    assert_ne!(histories, []);
    for (name, json) in histories {
        let history = WorkflowHistory::from_json(json.as_bytes()).expect("a history");
        if let Err(error) = replayer().replay_workflow(history).await {
            panic!("{name}: {error}");
        }
    }
}

#[tokio::test]
async fn a_run_of_other_code_does_not_replay() {
    for (name, json) in histories() {
        let other = json.replace("load_official_rates", "load_other_rates");
        assert_ne!(other, json, "{name}");
        let history = WorkflowHistory::from_json(other.as_bytes()).expect("a history");
        assert!(replayer().replay_workflow(history).await.is_err(), "{name}");
    }
}
