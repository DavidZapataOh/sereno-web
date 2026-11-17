//! Measures RTT from Colombian last-mile networks to candidate AWS regions with RIPE Atlas and
//! picks the region. Every input and output file is passed explicitly.

mod atlas;
mod config;
mod credits;
mod decision;
mod probes;
mod results;
mod summary;

use std::collections::{BTreeMap, HashMap};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use clap::{Parser, Subcommand, ValueEnum};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;
use serde_json::value::RawValue;

use crate::atlas::Atlas;
use crate::config::LatencyConfig;
use crate::decision::{DecisionError, RegionEvidence, choose_region};
use crate::probes::{Combination, Probe, assign};
use crate::results::parse_ping_results;
use crate::summary::summarize;

/// Measurements must start in the future; leave room for the API to schedule them.
const SCHEDULING_LEAD_S: i64 = 600;

#[derive(Debug, thiserror::Error)]
pub enum LatencyError {
    #[error("invalid configuration: {0}")]
    Config(String),
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{path}: {message}")]
    File { path: PathBuf, message: String },
    #[error("RIPE Atlas request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("RIPE Atlas answered HTTP {status}: {body}")]
    Api { status: u16, body: String },
    #[error("RIPE Atlas API key: {0}")]
    Key(String),
    #[error(transparent)]
    Decision(#[from] DecisionError),
}

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Select up to `probes_per_combination` stable probes per (city, operator).
    SelectProbes {
        /// Output: selected probes.
        #[arg(long)]
        probes: PathBuf,
    },
    /// Schedule one ping per target and day inside the peak window, plus one ICMP traceroute.
    Create {
        /// Region → IPv4 map, e.g. `terraform output -json latency_targets`.
        #[arg(long)]
        targets: PathBuf,
        /// Selected probes, from `select-probes`.
        #[arg(long)]
        probes: PathBuf,
        /// Output: created measurement ids. Must not exist yet.
        #[arg(long, required_unless_present = "dry_run")]
        measurements: Option<PathBuf>,
        /// Print the credit estimate and exit 1 if it exceeds the budget; creates nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Download the results of every measurement.
    Fetch {
        #[arg(long)]
        measurements: PathBuf,
        /// Output: raw results per measurement.
        #[arg(long)]
        results: PathBuf,
    },
    /// Peak-window latency per region and (city, operator).
    Summarize {
        #[arg(long)]
        probes: PathBuf,
        #[arg(long)]
        results: PathBuf,
        #[arg(long, value_enum)]
        format: Format,
        /// Exit 1 if any combination lacks `min_samples` received packets.
        #[arg(long)]
        strict: bool,
    },
    /// Apply the region rule to assembled evidence.
    ChooseRegion {
        #[arg(long)]
        evidence: PathBuf,
    },
    /// Stop every measurement that is still scheduled or running.
    Stop {
        #[arg(long)]
        measurements: PathBuf,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Markdown,
    Json,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Ping,
    Traceroute,
}

#[derive(Serialize, Deserialize)]
struct MeasurementRecord {
    id: u64,
    region: String,
    kind: Kind,
    start_time: i64,
    stop_time: Option<i64>,
}

#[derive(Serialize, Deserialize)]
struct FetchedMeasurement {
    id: u64,
    region: String,
    kind: Kind,
    results: Box<RawValue>,
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Result<ExitCode, LatencyError> {
    let cfg = LatencyConfig::embedded()?;
    match command {
        Command::SelectProbes { probes } => select_probes(&cfg, &probes),
        Command::Create {
            targets,
            probes,
            measurements,
            dry_run,
        } => create(
            &cfg,
            &targets,
            &probes,
            measurements.as_deref().filter(|_| !dry_run),
        ),
        Command::Fetch {
            measurements,
            results,
        } => fetch(&measurements, &results),
        Command::Summarize {
            probes,
            results,
            format,
            strict,
        } => summarize_cmd(&cfg, &probes, &results, format, strict),
        Command::ChooseRegion { evidence } => {
            let evidence: Vec<RegionEvidence> = read_json(&evidence)?;
            let choice = choose_region(&evidence, cfg.max_p95_ms)?;
            println!("{}", serde_json::to_string_pretty(&choice)?);
            Ok(ExitCode::SUCCESS)
        }
        Command::Stop { measurements } => stop(&measurements),
    }
}

fn select_probes(cfg: &LatencyConfig, out: &Path) -> Result<ExitCode, LatencyError> {
    let atlas = Atlas::public()?;
    let mut by_combination: HashMap<Combination, Vec<Probe>> = HashMap::new();
    for operator in &cfg.operators {
        for &asn in &operator.asns {
            for probe in atlas.probes(&cfg.country_code, asn, &cfg.probe_tag)? {
                if let Some(c) = assign(&probe, cfg) {
                    by_combination.entry(c).or_default().push(probe);
                }
            }
        }
    }
    let mut selected = Vec::new();
    for city in &cfg.cities {
        for operator in &cfg.operators {
            let c = Combination {
                city: city.name.clone(),
                operator: operator.name.clone(),
            };
            let mut found = by_combination.remove(&c).unwrap_or_default();
            found.sort_by_key(|p| p.id);
            found.truncate(cfg.probes_per_combination);
            eprintln!(
                "{} / {}: {} of {} probes",
                city.name,
                operator.name,
                found.len(),
                cfg.probes_per_combination
            );
            selected.extend(found);
        }
    }
    write_json(out, &selected)?;
    Ok(ExitCode::SUCCESS)
}

fn create(
    cfg: &LatencyConfig,
    targets: &Path,
    probes: &Path,
    out: Option<&Path>,
) -> Result<ExitCode, LatencyError> {
    let targets: BTreeMap<String, Ipv4Addr> = read_json(targets)?;
    let probes: Vec<Probe> = read_json(probes)?;
    if targets.is_empty() || probes.is_empty() {
        return Err(LatencyError::Config(
            "targets and probes must not be empty".into(),
        ));
    }
    let budget = credits::check_budget(cfg, probes.len(), targets.len());
    let cost = budget.unwrap_or_else(|cost| cost);
    println!(
        "{} probes × {} targets × {} days: at most {cost} credits (budget {})",
        probes.len(),
        targets.len(),
        cfg.measurement.duration_days,
        cfg.credits_budget
    );
    if budget.is_err() {
        eprintln!("error: plan exceeds the credit budget");
        return Ok(ExitCode::FAILURE);
    }
    let first = cfg.peak_window.next_start(unix_now() + SCHEDULING_LEAD_S);
    let traceroute_at = first - cfg.peak_window.start_s + cfg.measurement.traceroute_at_s;
    let Some(out) = out else {
        println!("dry run: first window starts at {first}, traceroute at {traceroute_at}");
        return Ok(ExitCode::SUCCESS);
    };
    if out.exists() {
        return Err(file_error(
            out,
            "already exists; refusing to lose measurement ids",
        ));
    }

    let atlas = Atlas::authenticated()?;
    let probe_set = json!([{
        "type": "probes",
        "value": probes.iter().map(|p| p.id.to_string()).collect::<Vec<_>>().join(","),
        "requested": probes.len(),
    }]);
    let m = &cfg.measurement;
    let mut created: Vec<MeasurementRecord> = Vec::new();
    let mut schedule = |kind: Kind, start: i64, stop: Option<i64>| -> Result<(), LatencyError> {
        let definitions: Vec<_> = targets
            .iter()
            .map(|(region, ip)| match kind {
                Kind::Ping => json!({
                    "type": "ping", "af": 4, "target": ip.to_string(),
                    "description": format!("smoke-latency ping {region}"),
                    "packets": m.packets, "size": m.packet_size, "interval": m.interval_s,
                }),
                Kind::Traceroute => json!({
                    "type": "traceroute", "af": 4, "target": ip.to_string(), "protocol": "ICMP",
                    "description": format!("smoke-latency traceroute {region}"),
                    "packets": m.packets, "size": m.packet_size,
                }),
            })
            .collect();
        let mut body = json!({
            "definitions": definitions,
            "probes": probe_set,
            "start_time": start,
            "is_oneoff": kind == Kind::Traceroute,
        });
        if let Some(stop) = stop {
            body["stop_time"] = json!(stop);
        }
        let ids = atlas.create(&body)?;
        for (id, region) in ids.into_iter().zip(targets.keys()) {
            println!("created {kind:?} {id} → {region}");
            created.push(MeasurementRecord {
                id,
                region: region.clone(),
                kind,
                start_time: start,
                stop_time: stop,
            });
        }
        // Written after every request so a partial run can still be stopped.
        write_json(out, &created)
    };
    for day in 0..i64::from(m.duration_days) {
        let start = first + day * 86_400;
        schedule(Kind::Ping, start, Some(start + cfg.peak_window.len_s()))?;
    }
    schedule(Kind::Traceroute, traceroute_at, None)?;
    Ok(ExitCode::SUCCESS)
}

fn fetch(measurements: &Path, out: &Path) -> Result<ExitCode, LatencyError> {
    let records: Vec<MeasurementRecord> = read_json(measurements)?;
    let atlas = Atlas::public()?;
    let mut fetched = Vec::with_capacity(records.len());
    for r in records {
        let body = atlas.results(r.id)?;
        let results: Box<RawValue> = serde_json::from_str(&body)?;
        eprintln!("fetched {} ({:?} → {})", r.id, r.kind, r.region);
        fetched.push(FetchedMeasurement {
            id: r.id,
            region: r.region,
            kind: r.kind,
            results,
        });
    }
    write_json(out, &fetched)?;
    Ok(ExitCode::SUCCESS)
}

fn summarize_cmd(
    cfg: &LatencyConfig,
    probes: &Path,
    results: &Path,
    format: Format,
    strict: bool,
) -> Result<ExitCode, LatencyError> {
    let probes: Vec<Probe> = read_json(probes)?;
    let assignment: HashMap<u64, Combination> = probes
        .iter()
        .filter_map(|p| assign(p, cfg).map(|c| (p.id, c)))
        .collect();
    let fetched: Vec<FetchedMeasurement> = read_json(results)?;
    let mut samples = Vec::new();
    for m in fetched.iter().filter(|m| m.kind == Kind::Ping) {
        samples.extend(
            parse_ping_results(m.results.get())?
                .into_iter()
                .map(|s| (m.region.clone(), s)),
        );
    }
    let rows = summarize(&samples, &assignment, cfg);
    match format {
        Format::Markdown => print!("{}", summary::markdown(&rows)),
        Format::Json => println!("{}", serde_json::to_string_pretty(&rows)?),
    }
    let insufficient = rows.iter().filter(|r| !r.sufficient).count();
    if insufficient > 0 {
        eprintln!(
            "{insufficient} of {} rows below {} samples",
            rows.len(),
            cfg.min_samples
        );
    }
    Ok(if strict && (insufficient > 0 || rows.is_empty()) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

fn stop(measurements: &Path) -> Result<ExitCode, LatencyError> {
    let records: Vec<MeasurementRecord> = read_json(measurements)?;
    let atlas = Atlas::authenticated()?;
    for r in records {
        let status = atlas.status(r.id)?;
        if status.is_active() {
            atlas.stop(r.id)?;
            println!("stopped {}", r.id);
        } else {
            println!("{} already {}", r.id, status.name);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn file_error(path: &Path, message: impl std::fmt::Display) -> LatencyError {
    LatencyError::File {
        path: path.to_owned(),
        message: message.to_string(),
    }
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, LatencyError> {
    let text = std::fs::read_to_string(path).map_err(|e| file_error(path, e))?;
    serde_json::from_str(&text).map_err(|e| file_error(path, e))
}

fn write_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<(), LatencyError> {
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    std::fs::write(path, text).map_err(|e| file_error(path, e))
}
