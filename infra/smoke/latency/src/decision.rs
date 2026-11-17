use serde::{Deserialize, Serialize};

use crate::probes::Combination;
use crate::summary::Row;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionEvidence {
    pub region: String,
    pub rows: Vec<Row>,
    pub services_ok: bool,
    pub legal_ok: bool,
    /// Monthly cost at 1,000 users of the `lean` profile, in US cents.
    pub monthly_cost_usd_cents_1k: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RegionChoice {
    pub region: String,
    pub worst_p95_ms: f64,
    /// Combinations without enough samples in the chosen region: reported, never counted.
    pub missing: Vec<Combination>,
    pub rejected: Vec<(String, Rejection)>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Rejection {
    LatencyOverLimit { worst_p95_ms: f64 },
    MissingServices,
    NoLegalMechanism,
    NoSufficientData,
}

#[derive(Debug, thiserror::Error)]
pub enum DecisionError {
    #[error("no eligible region: {rejected:?}")]
    NoEligibleRegion { rejected: Vec<(String, Rejection)> },
}

/// Eligible: services and a legal transfer mechanism available, and the worst p95 among
/// sufficient combinations within `max_p95_ms`. The cheapest eligible region at 1,000 users
/// wins; ties go to the region name.
///
/// # Errors
/// [`DecisionError::NoEligibleRegion`] when every region is rejected.
pub fn choose_region(
    evidence: &[RegionEvidence],
    max_p95_ms: f64,
) -> Result<RegionChoice, DecisionError> {
    let mut eligible = Vec::new();
    let mut rejected = Vec::new();
    for ev in evidence {
        match judge(ev, max_p95_ms) {
            Ok(worst) => eligible.push((ev, worst)),
            Err(r) => rejected.push((ev.region.clone(), r)),
        }
    }
    let (ev, worst_p95_ms) = eligible
        .into_iter()
        .min_by(|(a, _), (b, _)| {
            a.monthly_cost_usd_cents_1k
                .cmp(&b.monthly_cost_usd_cents_1k)
                .then_with(|| a.region.cmp(&b.region))
        })
        .ok_or_else(|| DecisionError::NoEligibleRegion {
            rejected: rejected.clone(),
        })?;
    Ok(RegionChoice {
        region: ev.region.clone(),
        worst_p95_ms,
        missing: own_rows(ev)
            .filter(|r| !r.sufficient)
            .map(|r| r.combination.clone())
            .collect(),
        rejected,
    })
}

/// Rows measured against this region; rows of other regions never decide it.
fn own_rows(ev: &RegionEvidence) -> impl Iterator<Item = &Row> {
    ev.rows.iter().filter(move |r| r.region == ev.region)
}

fn judge(ev: &RegionEvidence, max_p95_ms: f64) -> Result<f64, Rejection> {
    if !ev.services_ok {
        return Err(Rejection::MissingServices);
    }
    if !ev.legal_ok {
        return Err(Rejection::NoLegalMechanism);
    }
    let worst = own_rows(ev)
        .filter(|r| r.sufficient)
        .filter_map(|r| r.p95_ms)
        .max_by(f64::total_cmp)
        .ok_or(Rejection::NoSufficientData)?;
    if worst > max_p95_ms {
        return Err(Rejection::LatencyOverLimit {
            worst_p95_ms: worst,
        });
    }
    Ok(worst)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn combo(city: &str, operator: &str) -> Combination {
        Combination {
            city: city.into(),
            operator: operator.into(),
        }
    }

    fn row(region: &str, city: &str, operator: &str, p95: f64, sufficient: bool) -> Row {
        Row {
            region: region.into(),
            combination: combo(city, operator),
            probes: 5,
            samples: if sufficient { 1200 } else { 400 },
            loss_pct: 0.5,
            p50_ms: sufficient.then_some(p95 - 20.0),
            p95_ms: sufficient.then_some(p95),
            sufficient,
        }
    }

    fn ev(region: &str, worst_p95: f64, cost: u64) -> RegionEvidence {
        RegionEvidence {
            region: region.into(),
            rows: vec![
                row(region, "Bogotá", "Claro", worst_p95 - 10.0, true),
                row(region, "Barranquilla", "Tigo", worst_p95, true),
            ],
            services_ok: true,
            legal_ok: true,
            monthly_cost_usd_cents_1k: cost,
        }
    }

    fn ev_with_gap(region: &str) -> RegionEvidence {
        let mut e = ev(region, 90.0, 500);
        e.rows[1] = row(region, "Barranquilla", "Tigo", 0.0, false);
        e
    }

    #[test]
    fn cheapest_eligible_region_wins() -> Result<(), DecisionError> {
        let c = choose_region(
            &[ev("us-east-1", 90.0, 500), ev("sa-east-1", 110.0, 450)],
            120.0,
        )?;
        assert_eq!(c.region, "sa-east-1");
        assert_eq!(c.worst_p95_ms, 110.0);
        Ok(())
    }

    #[test]
    fn region_over_limit_is_rejected_even_if_cheaper() -> Result<(), DecisionError> {
        let c = choose_region(
            &[ev("us-east-1", 90.0, 500), ev("sa-east-1", 130.0, 400)],
            120.0,
        )?;
        assert_eq!(c.region, "us-east-1");
        assert_eq!(
            c.rejected,
            vec![(
                "sa-east-1".to_owned(),
                Rejection::LatencyOverLimit {
                    worst_p95_ms: 130.0
                }
            )]
        );
        Ok(())
    }

    #[test]
    fn region_missing_services_is_rejected() -> Result<(), DecisionError> {
        let mut cheap = ev("sa-east-1", 80.0, 100);
        cheap.services_ok = false;
        let c = choose_region(&[ev("us-east-1", 90.0, 500), cheap], 120.0)?;
        assert_eq!(c.region, "us-east-1");
        assert_eq!(
            c.rejected,
            vec![("sa-east-1".to_owned(), Rejection::MissingServices)]
        );
        Ok(())
    }

    #[test]
    fn no_eligible_region_is_an_error() {
        assert!(choose_region(&[ev("us-east-1", 130.0, 500)], 120.0).is_err());
    }

    #[test]
    fn missing_combinations_are_listed_in_choice() -> Result<(), DecisionError> {
        let c = choose_region(&[ev_with_gap("us-east-1")], 120.0)?;
        assert_eq!(c.missing, vec![combo("Barranquilla", "Tigo")]);
        assert_eq!(c.worst_p95_ms, 80.0);
        Ok(())
    }
}
