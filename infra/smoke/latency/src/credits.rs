//! Credit costs from <https://atlas.ripe.net/docs/getting-started/credits>

use crate::config::LatencyConfig;

/// A one-off result costs twice a periodic one.
const ONE_OFF_FACTOR: u64 = 2;

/// Ping unit cost: `N × (int(S/1500) + 1)`.
pub fn ping_result_cost(packets: u32, packet_size: u32) -> u64 {
    u64::from(packets) * (u64::from(packet_size / 1500) + 1)
}

/// Traceroute unit cost: `10 × N × (int(S/1500) + 1)`.
pub fn traceroute_result_cost(packets: u32, packet_size: u32) -> u64 {
    10 * ping_result_cost(packets, packet_size)
}

/// Upper bound on results per probe in one peak window: one per interval plus one at the edge.
pub fn results_per_window(cfg: &LatencyConfig) -> u64 {
    let window = u64::try_from(cfg.peak_window.len_s()).unwrap_or(0);
    window.div_ceil(u64::from(cfg.measurement.interval_s)) + 1
}

/// Credits for the whole plan: a periodic ping per target and day limited to the peak window,
/// plus one one-off ICMP traceroute per target.
pub fn plan_cost(cfg: &LatencyConfig, probes: usize, targets: usize) -> u64 {
    let m = &cfg.measurement;
    let probe_targets = u64::try_from(probes * targets).unwrap_or(u64::MAX);
    let ping = probe_targets
        * u64::from(m.duration_days)
        * results_per_window(cfg)
        * ping_result_cost(m.packets, m.packet_size);
    let traceroute =
        probe_targets * ONE_OFF_FACTOR * traceroute_result_cost(m.packets, m.packet_size);
    ping + traceroute
}

/// `Ok(cost)` when the plan fits `credits_budget`, `Err(cost)` otherwise.
///
/// # Errors
/// The plan cost, when it exceeds the budget.
pub fn check_budget(cfg: &LatencyConfig, probes: usize, targets: usize) -> Result<u64, u64> {
    let cost = plan_cost(cfg, probes, targets);
    if cost <= cfg.credits_budget {
        Ok(cost)
    } else {
        Err(cost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_config;

    #[test]
    fn credit_estimate_uses_documented_formula() {
        assert_eq!(ping_result_cost(3, 48), 3);
        assert_eq!(ping_result_cost(3, 1500), 6);
        assert_eq!(traceroute_result_cost(3, 40), 30);
    }

    /// Two targets (us-east-1, sa-east-1): 7 × 61 × 3 + 2 × 30 = 1,341 credits per probe-target.
    #[test]
    fn plan_fits_credit_budget() {
        let cfg = test_config();
        assert_eq!(
            check_budget(&cfg, 6, 2),
            Ok(16_092),
            "the 6 probes measured on 2026-11-17"
        );
        assert_eq!(
            check_budget(&cfg, 18, 2),
            Ok(48_276),
            "largest selection that fits"
        );
    }

    #[test]
    fn plan_over_budget_is_rejected() {
        let cfg = test_config();
        assert_eq!(check_budget(&cfg, 19, 2), Err(50_958));
        assert_eq!(
            check_budget(&cfg, 60, 2),
            Err(160_920),
            "full 12 × 5 selection"
        );
    }
}
