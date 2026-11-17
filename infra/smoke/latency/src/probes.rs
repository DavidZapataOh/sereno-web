use serde::{Deserialize, Serialize};

use crate::LatencyError;
use crate::config::LatencyConfig;

/// Mean Earth radius (IUGG), km.
const EARTH_RADIUS_KM: f64 = 6_371.008_8;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Probe {
    pub id: u64,
    pub asn_v4: Option<u32>,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Combination {
    pub city: String,
    pub operator: String,
}

/// One page of `GET /api/v2/probes/`.
#[derive(Deserialize)]
struct ProbePage {
    results: Vec<ApiProbe>,
}

#[derive(Deserialize)]
struct ApiProbe {
    id: u64,
    asn_v4: Option<u32>,
    geometry: Option<Geometry>,
}

/// `GeoJSON` point: `coordinates` is `[lon, lat]`.
#[derive(Deserialize)]
struct Geometry {
    coordinates: (f64, f64),
}

/// Parses one page of the RIPE Atlas probes API. Probes without a location are dropped: they
/// cannot be assigned to a city.
///
/// # Errors
/// Returns [`LatencyError::Json`] if the body is not a probes page.
pub fn parse_probes(json: &str) -> Result<Vec<Probe>, LatencyError> {
    Ok(serde_json::from_str::<ProbePage>(json)?
        .results
        .into_iter()
        .filter_map(|p| {
            let (lon, lat) = p.geometry?.coordinates;
            Some(Probe {
                id: p.id,
                asn_v4: p.asn_v4,
                lat,
                lon,
            })
        })
        .collect())
}

/// The (city, operator) a probe stands for: its ASN belongs to a configured operator and it lies
/// within `radius_km` of a city centroid (nearest city wins).
pub fn assign(probe: &Probe, cfg: &LatencyConfig) -> Option<Combination> {
    let asn = probe.asn_v4?;
    let operator = cfg.operators.iter().find(|o| o.asns.contains(&asn))?;
    let city = cfg
        .cities
        .iter()
        .map(|c| (c, haversine_km(probe.lat, probe.lon, c.lat, c.lon)))
        .filter(|(_, d)| *d <= cfg.radius_km)
        .min_by(|a, b| a.1.total_cmp(&b.1))?
        .0;
    Some(Combination {
        city: city.name.clone(),
        operator: operator.name.clone(),
    })
}

fn haversine_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let (p1, p2) = (lat1.to_radians(), lat2.to_radians());
    let dp = p2 - p1;
    let dl = (lon2 - lon1).to_radians();
    let h = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * EARTH_RADIUS_KM * h.sqrt().asin()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_config;

    const FIXTURE: &str = include_str!("../tests/fixtures/probes-co.json");

    fn probe_at(lat: f64, lon: f64, asn: u32) -> Probe {
        Probe {
            id: 1,
            asn_v4: Some(asn),
            lat,
            lon,
        }
    }

    fn combo(city: &str, operator: &str) -> Combination {
        Combination {
            city: city.into(),
            operator: operator.into(),
        }
    }

    #[test]
    fn parse_probes_reads_lon_lat_order() -> Result<(), LatencyError> {
        let p = &parse_probes(FIXTURE)?[0];
        assert_eq!(p.id, 27227);
        assert!((p.lat - 4.7305).abs() < 1e-6);
        assert!((p.lon - -74.0515).abs() < 1e-6);
        Ok(())
    }

    #[test]
    fn assigns_probe_within_radius_to_city() {
        assert_eq!(
            assign(&probe_at(4.70, -74.05, 3816), &test_config()).unwrap(),
            combo("Bogotá", "Movistar")
        );
    }

    #[test]
    fn probe_outside_all_cities_is_unassigned() {
        assert!(assign(&probe_at(7.89, -72.50, 3816), &test_config()).is_none());
    }

    #[test]
    fn probe_with_unlisted_asn_is_unassigned() {
        assert!(assign(&probe_at(4.70, -74.05, 64512), &test_config()).is_none());
    }
}
