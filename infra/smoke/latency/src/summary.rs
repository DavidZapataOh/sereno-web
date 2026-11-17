use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::config::{LatencyConfig, PeakWindow};
use crate::probes::Combination;
use crate::results::Sample;

/// Latency of one region from one (city, operator), peak window only.
///
/// `samples` counts received packets: percentiles and the `min_samples` threshold use them, and
/// lost packets only enter `loss_pct`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub region: String,
    pub combination: Combination,
    pub probes: usize,
    pub samples: usize,
    pub loss_pct: f64,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub sufficient: bool,
}

pub fn in_peak_window(ts: i64, w: &PeakWindow) -> bool {
    let local_s = (ts + w.utc_offset_s).rem_euclid(86_400);
    (w.start_s..w.end_s).contains(&local_s)
}

/// Nearest-rank percentile: the value at rank `ceil(p/100 × n)` of an ascending slice.
///
/// # Panics
/// If `sorted` is empty.
pub fn percentile_nearest_rank(sorted: &[f64], p: f64) -> f64 {
    assert!(!sorted.is_empty(), "percentile of an empty set");
    #[expect(
        clippy::cast_precision_loss,
        reason = "sample counts stay far below 2^52"
    )]
    let n = sorted.len() as f64;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rank is in 1..=n after clamping"
    )]
    let rank = ((p / 100.0 * n).ceil() as usize).clamp(1, sorted.len());
    sorted[rank - 1]
}

#[derive(Default)]
struct Tally {
    probes: HashSet<u64>,
    sent: usize,
    rtts: Vec<f64>,
}

/// One row per region seen in `samples` and per configured (city, operator), in config order, so
/// a combination without probes or data is reported as insufficient instead of disappearing.
pub fn summarize(
    samples: &[(String, Sample)],
    assignment: &HashMap<u64, Combination>,
    cfg: &LatencyConfig,
) -> Vec<Row> {
    let combinations: Vec<Combination> = cfg
        .cities
        .iter()
        .flat_map(|city| {
            cfg.operators.iter().map(|operator| Combination {
                city: city.name.clone(),
                operator: operator.name.clone(),
            })
        })
        .collect();
    let probe_combination: HashMap<u64, usize> = assignment
        .iter()
        .filter_map(|(id, c)| combinations.iter().position(|x| x == c).map(|i| (*id, i)))
        .collect();

    let mut tallies: HashMap<(&str, usize), Tally> = HashMap::new();
    for (region, s) in samples {
        let Some(&i) = probe_combination.get(&s.probe_id) else {
            continue;
        };
        if !in_peak_window(s.timestamp, &cfg.peak_window) {
            continue;
        }
        let t = tallies.entry((region.as_str(), i)).or_default();
        t.probes.insert(s.probe_id);
        t.sent += 1;
        t.rtts.extend(s.rtt_ms);
    }

    let regions: BTreeSet<&str> = samples.iter().map(|(r, _)| r.as_str()).collect();
    let mut rows = Vec::with_capacity(regions.len() * combinations.len());
    for region in regions {
        for (i, combination) in combinations.iter().enumerate() {
            let mut t = tallies.remove(&(region, i)).unwrap_or_default();
            rows.push(row(region, combination.clone(), &mut t, cfg.min_samples));
        }
    }
    rows
}

fn row(region: &str, combination: Combination, t: &mut Tally, min_samples: usize) -> Row {
    let samples = t.rtts.len();
    let sufficient = samples >= min_samples && samples > 0;
    t.rtts.sort_by(f64::total_cmp);
    #[expect(
        clippy::cast_precision_loss,
        reason = "packet counts stay far below 2^52"
    )]
    let loss_pct = if t.sent == 0 {
        0.0
    } else {
        (t.sent - samples) as f64 * 100.0 / t.sent as f64
    };
    Row {
        region: region.to_owned(),
        combination,
        probes: t.probes.len(),
        samples,
        loss_pct,
        p50_ms: sufficient.then(|| percentile_nearest_rank(&t.rtts, 50.0)),
        p95_ms: sufficient.then(|| percentile_nearest_rank(&t.rtts, 95.0)),
        sufficient,
    }
}

pub fn markdown(rows: &[Row]) -> String {
    let ms = |v: Option<f64>| v.map_or_else(|| "—".to_owned(), |v| format!("{v:.1}"));
    let mut out = String::from(
        "| Region | City | Operator | Probes | Samples | Loss % | p50 ms | p95 ms | Sufficient |\n\
         |---|---|---|---:|---:|---:|---:|---:|---|\n",
    );
    for r in rows {
        let loss = if r.probes == 0 {
            "—".to_owned()
        } else {
            format!("{:.1}", r.loss_pct)
        };
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            r.region,
            r.combination.city,
            r.combination.operator,
            r.probes,
            r.samples,
            loss,
            ms(r.p50_ms),
            ms(r.p95_ms),
            if r.sufficient { "yes" } else { "no" },
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LatencyError;
    use crate::config::test_config;
    use crate::probes::{Probe, parse_probes};
    use crate::results::parse_ping_results;

    /// Unix seconds for `YYYY-MM-DDTHH:MM:SSZ` (days-from-civil, proleptic Gregorian).
    fn ts(text: &str) -> i64 {
        let field = |r: std::ops::Range<usize>| text[r].parse::<i64>().unwrap();
        let (year, month, day) = (field(0..4), field(5..7), field(8..10));
        let year = if month <= 2 { year - 1 } else { year };
        let era = year.div_euclid(400);
        let year_of_era = year - era * 400;
        let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        let days = era * 146_097 + day_of_era - 719_468;
        days * 86_400 + field(11..13) * 3_600 + field(14..16) * 60 + field(17..19)
    }

    const PEAK: &str = "2026-11-20T00:30:00Z";

    fn assignment() -> HashMap<u64, Combination> {
        HashMap::from([(
            1,
            Combination {
                city: "Bogotá".into(),
                operator: "Claro".into(),
            },
        )])
    }

    fn packets(received: usize, lost: usize) -> Vec<(String, Sample)> {
        let t = ts(PEAK);
        (0..received)
            .map(|i| Some(f64::from(u32::try_from(i % 100).unwrap()) + 1.0))
            .chain((0..lost).map(|_| None))
            .map(|rtt_ms| {
                (
                    "us-east-1".to_owned(),
                    Sample {
                        probe_id: 1,
                        timestamp: t,
                        rtt_ms,
                    },
                )
            })
            .collect()
    }

    fn one_to_hundred() -> Vec<f64> {
        (1..=100).map(f64::from).collect()
    }

    #[test]
    fn peak_window_handles_utc_day_rollover() {
        let w = test_config().peak_window;
        assert!(in_peak_window(ts("2026-11-20T00:30:00Z"), &w));
        assert!(!in_peak_window(ts("2026-11-20T03:30:00Z"), &w));
        assert!(!in_peak_window(ts("2026-11-19T23:59:00Z"), &w));
    }

    #[test]
    fn nearest_rank_p95_of_1_to_100_is_95() {
        assert_eq!(percentile_nearest_rank(&one_to_hundred(), 95.0), 95.0);
    }

    #[test]
    fn insufficient_combination_is_reported_not_counted() {
        let r = summarize(&packets(999, 0), &assignment(), &test_config());
        assert_eq!(
            r[0].combination,
            Combination {
                city: "Bogotá".into(),
                operator: "Claro".into()
            }
        );
        assert_eq!(r[0].samples, 999);
        assert!(!r[0].sufficient && r[0].p95_ms.is_none() && r[0].p50_ms.is_none());
        assert_eq!(r.len(), 12, "every configured combination is reported");
        assert!(r[1..].iter().all(|row| row.probes == 0 && !row.sufficient));
    }

    #[test]
    fn loss_pct_counts_timeouts() {
        let r = summarize(&packets(1000, 1000), &assignment(), &test_config());
        assert_eq!(r[0].loss_pct, 50.0);
        assert_eq!(r[0].samples, 1000, "samples are received packets");
        assert!(r[0].sufficient);
        assert_eq!(r[0].p95_ms, Some(95.0));
    }

    #[test]
    fn real_ping_fixture_summarizes_end_to_end() -> Result<(), LatencyError> {
        let cfg = test_config();
        let probes: Vec<Probe> = parse_probes(include_str!("../tests/fixtures/probes-co.json"))?;
        let assignment: HashMap<u64, Combination> = probes
            .iter()
            .filter_map(|p| crate::probes::assign(p, &cfg).map(|c| (p.id, c)))
            .collect();
        let samples: Vec<(String, Sample)> =
            parse_ping_results(include_str!("../tests/fixtures/ping-results.json"))?
                .into_iter()
                .map(|s| ("us-east-1".to_owned(), s))
                .collect();
        assert_eq!(samples.len(), 60);
        assert_eq!(
            samples.iter().filter(|(_, s)| s.rtt_ms.is_none()).count(),
            15
        );

        let rows = summarize(&samples, &assignment, &cfg);
        let row = |city: &str| {
            rows.iter()
                .find(|r| r.combination.city == city && r.combination.operator == "Movistar")
                .unwrap()
        };
        let (bogota, medellin) = (row("Bogotá"), row("Medellín"));
        assert_eq!(
            (bogota.probes, bogota.samples, bogota.loss_pct),
            (2, 15, 50.0)
        );
        assert_eq!(
            (medellin.probes, medellin.samples, medellin.loss_pct),
            (2, 30, 0.0)
        );
        assert!(rows.iter().all(|r| !r.sufficient && r.p95_ms.is_none()));
        Ok(())
    }
}
