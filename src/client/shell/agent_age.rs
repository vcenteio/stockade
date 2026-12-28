//! How long each agent has been in its current state, as shown in the agent panel.

use super::*;

const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
const DAY_MS: u64 = 24 * HOUR_MS;

/// Compact age of a state. The timestamp comes from the endpoint's clock, so a
/// remote host running ahead of this one reads as a change that just happened.
pub(super) fn label(changed_unix_ms: u64, now_unix_ms: u64) -> String {
    let age = now_unix_ms.saturating_sub(changed_unix_ms);
    if age < MINUTE_MS {
        "<1m".to_owned()
    } else if age < HOUR_MS {
        format!("{}m", age / MINUTE_MS)
    } else if age < DAY_MS {
        format!("{}h", age / HOUR_MS)
    } else {
        format!("{}d", age / DAY_MS)
    }
}

/// When the label for this timestamp next reads differently.
fn next_label_change(changed_unix_ms: u64, now_unix_ms: u64) -> u64 {
    let age = now_unix_ms.saturating_sub(changed_unix_ms);
    let unit = if age < HOUR_MS {
        MINUTE_MS
    } else if age < DAY_MS {
        HOUR_MS
    } else {
        DAY_MS
    };
    changed_unix_ms.saturating_add((age / unit + 1).saturating_mul(unit))
}

impl ClientShellState {
    /// Remember when the ages just drawn go out of date. Called once per composed frame.
    pub(super) fn schedule_agent_age_refresh(&mut self) {
        self.agent_age_refresh_unix_ms = if self.config.agents.shows_state_age() {
            let now = crate::time::unix_ms();
            self.endpoints
                .iter()
                .filter_map(|endpoint| endpoint.snapshot.as_deref())
                .chain(self.snapshot.as_deref())
                .flat_map(|snapshot| &snapshot.agents)
                .filter_map(|agent| agent.state_changed_unix_ms)
                .map(|changed| next_label_change(changed, now))
                .min()
        } else {
            None
        };
    }

    pub(crate) fn tick_agent_ages(&mut self, now_unix_ms: u64) -> bool {
        if self
            .agent_age_refresh_unix_ms
            .is_none_or(|refresh| now_unix_ms < refresh)
        {
            return false;
        }
        self.agent_age_refresh_unix_ms = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_use_the_largest_whole_unit() {
        let start = 1_000;
        for (age, expected) in [
            (0, "<1m"),
            (MINUTE_MS - 1, "<1m"),
            (MINUTE_MS, "1m"),
            (HOUR_MS - 1, "59m"),
            (HOUR_MS, "1h"),
            (DAY_MS - 1, "23h"),
            (DAY_MS, "1d"),
            (9 * DAY_MS, "9d"),
        ] {
            assert_eq!(label(start, start + age), expected);
        }
    }

    #[test]
    fn an_endpoint_clock_ahead_of_this_one_reads_as_just_changed() {
        assert_eq!(label(10 * HOUR_MS, HOUR_MS), "<1m");
    }

    #[test]
    fn the_next_change_is_the_first_moment_the_label_differs() {
        let start = 1_000;
        for age in [0, 59_999, MINUTE_MS, 90_000, HOUR_MS, DAY_MS - 1, DAY_MS] {
            let now = start + age;
            let next = next_label_change(start, now);
            assert!(next > now);
            assert_eq!(label(start, next - 1), label(start, now));
            assert_ne!(label(start, next), label(start, now));
        }
    }
}
