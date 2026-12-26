use serde::Deserialize;

use crate::LatencyError;

/// One ping packet: `rtt_ms` is `None` when no reply came back (timeout or error).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub probe_id: u64,
    pub timestamp: i64,
    pub rtt_ms: Option<f64>,
}

/// Ping result, format of <https://atlas.ripe.net/docs/apis/measurement-result-format/>
#[derive(Deserialize)]
struct PingResult {
    prb_id: u64,
    timestamp: i64,
    #[serde(default)]
    result: Vec<Reply>,
}

#[derive(Deserialize)]
struct Reply {
    rtt: Option<f64>,
    dup: Option<u32>,
}

/// One sample per packet sent. A reply marked `dup` repeats an earlier packet and is skipped;
/// `{"x": "*"}` and `{"error": …}` carry no `rtt` and count as lost.
///
/// # Errors
/// Returns [`LatencyError::Json`] if the body is not an array of ping results.
pub fn parse_ping_results(json: &str) -> Result<Vec<Sample>, LatencyError> {
    let results: Vec<PingResult> = serde_json::from_str(json)?;
    Ok(results
        .into_iter()
        .flat_map(|r| {
            r.result
                .into_iter()
                .filter(|reply| reply.dup.is_none())
                .map(move |reply| Sample {
                    probe_id: r.prb_id,
                    timestamp: r.timestamp,
                    rtt_ms: reply.rtt,
                })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeouts_are_loss_not_zero_rtt() -> Result<(), LatencyError> {
        let s = parse_ping_results(
            r#"[{"prb_id":1,"timestamp":0,"result":[{"rtt":50.0},{"x":"*"}]}]"#,
        )?;
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].rtt_ms, Some(50.0));
        assert_eq!(s[1].rtt_ms, None);
        Ok(())
    }

    #[test]
    fn duplicate_replies_are_not_samples() -> Result<(), LatencyError> {
        // Real result line from built-in measurement 1001 (probe 1018907): 3 sent, 3 received, 1 duplicate.
        let s = parse_ping_results(
            r#"[{"prb_id":1018907,"timestamp":1794941246,"sent":3,"rcvd":3,"dup":1,"result":[{"rtt":143.237791},{"rtt":143.303609},{"dup":1,"rtt":143.349848},{"rtt":143.483262}]}]"#,
        )?;
        assert_eq!(s.len(), 3);
        assert!(s.iter().all(|x| x.rtt_ms.is_some()));
        Ok(())
    }
}
