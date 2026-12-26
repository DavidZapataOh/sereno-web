use serde::Deserialize;

use crate::LatencyError;

const DAY_S: i64 = 86_400;

#[derive(Debug, Clone)]
pub struct LatencyConfig {
    pub country_code: String,
    pub probe_tag: String,
    pub radius_km: f64,
    pub probes_per_combination: usize,
    pub min_samples: usize,
    pub max_p95_ms: f64,
    pub credits_budget: u64,
    pub measurement: Measurement,
    pub peak_window: PeakWindow,
    pub cities: Vec<City>,
    pub operators: Vec<Operator>,
}

#[derive(Debug, Clone)]
pub struct Measurement {
    pub packets: u32,
    pub packet_size: u32,
    pub interval_s: u32,
    pub duration_days: u32,
    /// Local time of the single traceroute, as seconds after local midnight.
    pub traceroute_at_s: i64,
}

/// Daily window in local time; it never crosses local midnight (`start_s < end_s`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::struct_field_names,
    reason = "the suffix names the unit: seconds"
)]
pub struct PeakWindow {
    pub start_s: i64,
    pub end_s: i64,
    pub utc_offset_s: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct City {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Operator {
    pub name: String,
    pub asns: Vec<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    country_code: String,
    probe_tag: String,
    radius_km: f64,
    probes_per_combination: usize,
    min_samples: usize,
    max_p95_ms: f64,
    credits_budget: u64,
    measurement: RawMeasurement,
    peak_window: RawPeakWindow,
    city: Vec<City>,
    operator: Vec<Operator>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMeasurement {
    packets: u32,
    packet_size: u32,
    interval_s: u32,
    duration_days: u32,
    traceroute_at: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPeakWindow {
    start: String,
    end: String,
    utc_offset: String,
}

impl LatencyConfig {
    /// Parses and validates `probes.toml`.
    ///
    /// # Errors
    /// Returns [`LatencyError::Config`] for malformed TOML, times or an empty window.
    pub fn from_toml(text: &str) -> Result<Self, LatencyError> {
        let raw: RawConfig =
            toml::from_str(text).map_err(|e| LatencyError::Config(e.to_string()))?;
        let peak_window = PeakWindow {
            start_s: clock_s(&raw.peak_window.start)?,
            end_s: clock_s(&raw.peak_window.end)?,
            utc_offset_s: utc_offset_s(&raw.peak_window.utc_offset)?,
        };
        if peak_window.start_s >= peak_window.end_s {
            return Err(LatencyError::Config(
                "peak_window must start before it ends on the same local day".into(),
            ));
        }
        if raw.measurement.interval_s == 0 || raw.measurement.duration_days == 0 {
            return Err(LatencyError::Config(
                "interval_s and duration_days must be positive".into(),
            ));
        }
        Ok(Self {
            country_code: raw.country_code,
            probe_tag: raw.probe_tag,
            radius_km: raw.radius_km,
            probes_per_combination: raw.probes_per_combination,
            min_samples: raw.min_samples,
            max_p95_ms: raw.max_p95_ms,
            credits_budget: raw.credits_budget,
            measurement: Measurement {
                packets: raw.measurement.packets,
                packet_size: raw.measurement.packet_size,
                interval_s: raw.measurement.interval_s,
                duration_days: raw.measurement.duration_days,
                traceroute_at_s: clock_s(&raw.measurement.traceroute_at)?,
            },
            peak_window,
            cities: raw.city,
            operators: raw.operator,
        })
    }

    /// The embedded `probes.toml`.
    ///
    /// # Errors
    /// Returns [`LatencyError::Config`] if the embedded file is invalid.
    pub fn embedded() -> Result<Self, LatencyError> {
        Self::from_toml(include_str!("../probes.toml"))
    }
}

impl PeakWindow {
    pub fn len_s(&self) -> i64 {
        self.end_s - self.start_s
    }

    /// UTC start of the first window that begins strictly after `not_before`.
    pub fn next_start(&self, not_before: i64) -> i64 {
        let local_day = (not_before + self.utc_offset_s).div_euclid(DAY_S);
        let start = local_day * DAY_S + self.start_s - self.utc_offset_s;
        if start > not_before {
            start
        } else {
            start + DAY_S
        }
    }
}

/// `"HH:MM"` → seconds after midnight.
fn clock_s(text: &str) -> Result<i64, LatencyError> {
    let bad = || LatencyError::Config(format!("expected HH:MM, got {text:?}"));
    let (h, m) = text.split_once(':').ok_or_else(bad)?;
    let (h, m): (i64, i64) = (h.parse().map_err(|_| bad())?, m.parse().map_err(|_| bad())?);
    if !(0..=24).contains(&h) || !(0..60).contains(&m) || h * 60 + m > 24 * 60 {
        return Err(bad());
    }
    Ok(h * 3_600 + m * 60)
}

/// `"-05:00"` → `-18000`.
fn utc_offset_s(text: &str) -> Result<i64, LatencyError> {
    let bad = || LatencyError::Config(format!("expected ±HH:MM, got {text:?}"));
    let (sign, rest) = match text.as_bytes().first() {
        Some(b'+') => (1, &text[1..]),
        Some(b'-') => (-1, &text[1..]),
        _ => return Err(bad()),
    };
    Ok(sign * clock_s(rest).map_err(|_| bad())?)
}

#[cfg(test)]
pub(crate) fn test_config() -> LatencyConfig {
    LatencyConfig::embedded().expect("probes.toml is valid")
}
