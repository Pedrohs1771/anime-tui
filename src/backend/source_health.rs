use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use super::stream::StreamCandidate;

const OPEN_AFTER_FAILURES: u32 = 3;
const COOLDOWN: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Default)]
struct HealthState {
    successes: u32,
    failures: u32,
    consecutive_failures: u32,
    retry_at: Option<Instant>,
}

impl HealthState {
    fn available(&self, now: Instant) -> bool {
        self.retry_at.is_none_or(|retry_at| retry_at <= now)
    }

    fn score(&self, now: Instant) -> i64 {
        let circuit_penalty = if self.available(now) { 0 } else { 10_000 };
        i64::from(self.failures) * 100 + i64::from(self.consecutive_failures) * 500 + circuit_penalty
            - i64::from(self.successes.min(50))
    }
}

static HEALTH: LazyLock<Mutex<HashMap<String, HealthState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn key(candidate: &StreamCandidate) -> String {
    format!("{}::{}", candidate.provider, candidate.host)
}

pub fn record_success(candidate: &StreamCandidate) {
    if let Ok(mut health) = HEALTH.lock() {
        let state = health.entry(key(candidate)).or_default();
        state.successes = state.successes.saturating_add(1);
        state.consecutive_failures = 0;
        state.retry_at = None;
    }
}

pub fn record_failure(candidate: &StreamCandidate) {
    if let Ok(mut health) = HEALTH.lock() {
        let state = health.entry(key(candidate)).or_default();
        state.failures = state.failures.saturating_add(1);
        state.consecutive_failures = state.consecutive_failures.saturating_add(1);
        if state.consecutive_failures >= OPEN_AFTER_FAILURES {
            state.retry_at = Some(Instant::now() + COOLDOWN);
        }
    }
}

pub fn rank(mut candidates: Vec<StreamCandidate>) -> Vec<StreamCandidate> {
    let Ok(health) = HEALTH.lock() else {
        return candidates;
    };
    let now = Instant::now();
    candidates.sort_by_key(|candidate| health.get(&key(candidate)).map_or(0, |state| state.score(now)));
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(provider: &str) -> StreamCandidate {
        StreamCandidate {
            provider: provider.to_string(),
            host: "media.test".to_string(),
            url: format!("https://media.test/{provider}.m3u8").parse().unwrap(),
            quality: None,
            audio: vec![],
            subtitles: vec![],
            headers: vec![],
            expires_at: None,
        }
    }

    #[test]
    fn repeated_failures_move_a_source_behind_a_healthy_fallback() {
        let failing = candidate("health-test-failing");
        let healthy = candidate("health-test-healthy");
        record_failure(&failing);
        record_failure(&failing);
        record_failure(&failing);
        record_success(&healthy);

        let ranked = rank(vec![failing, healthy]);

        assert_eq!("health-test-healthy", ranked[0].provider);
    }
}
