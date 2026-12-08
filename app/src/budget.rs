//! Daily data budget on metered networks, counted from the adapter's own byte counters.
//! Pure apart from the JSON file, so the day rollover and alert rules are unit-tested.
use chrono::{Duration, NaiveDateTime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Budget {
    day: String,
    used: BTreeMap<String, u64>,
    warned: BTreeSet<String>,
}

#[derive(Debug, PartialEq)]
pub enum Alert {
    /// 70% of the day's budget used.
    Warning { network: String, used_mb: u64, budget_mb: u64 },
    /// 100% used.
    Reached { network: String, used_mb: u64, budget_mb: u64 },
}

const MB: u64 = 1_048_576;

/// The budget day a local time belongs to: a reset hour of 4 means 03:59 still counts as yesterday.
pub fn day_key(now_local: NaiveDateTime, reset_hour: u32) -> String {
    (now_local - Duration::hours(i64::from(reset_hour.min(23)))).date().to_string()
}

/// Bytes moved since the last reading. Counters start over when an adapter reconnects;
/// then everything counted since the restart is new.
pub fn counter_delta(prev: u64, now: u64) -> u64 {
    if now >= prev { now - prev } else { now }
}

impl Budget {
    pub fn load(path: &Path) -> Budget {
        std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        std::fs::write(path, serde_json::to_string_pretty(self)?)
    }

    pub fn used_mb(&self, network: &str) -> u64 {
        self.used.get(network).copied().unwrap_or(0) / MB
    }

    /// Counts `bytes` against `network` for `day` and returns at most one alert. Each alert fires once
    /// per network per day; a budget of 0 counts usage but never alerts.
    pub fn add(&mut self, day: &str, network: &str, bytes: u64, budget_mb: u64) -> Option<Alert> {
        if self.day != day {
            *self = Budget { day: day.to_string(), ..Budget::default() };
        }
        let used = self.used.entry(network.to_string()).or_default();
        *used += bytes;
        let used_mb = *used / MB;
        if budget_mb == 0 {
            return None;
        }
        let network = network.to_string();
        let mut fire = |level: &str| self.warned.insert(format!("{network}|{level}"));
        if used_mb >= budget_mb {
            fire("70");
            fire("100").then_some(Alert::Reached { network: network.clone(), used_mb, budget_mb })
        } else if used_mb * 10 >= budget_mb * 7 {
            fire("70").then_some(Alert::Warning { network: network.clone(), used_mb, budget_mb })
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn at(h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 9).unwrap().and_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn reset_hour_moves_the_day_boundary() {
        assert_eq!(day_key(at(0, 30), 0), "2026-12-09");
        assert_eq!(day_key(at(3, 59), 4), "2026-12-08");
        assert_eq!(day_key(at(4, 0), 4), "2026-12-09");
    }

    #[test]
    fn counter_restart_counts_from_zero() {
        assert_eq!(counter_delta(100, 150), 50);
        assert_eq!(counter_delta(1_000, 40), 40);
    }

    #[test]
    fn alerts_fire_once_each_in_order() {
        let mut b = Budget::default();
        let d = "2026-12-09";
        assert_eq!(b.add(d, "moto", 600 * MB, 1000), None);
        assert!(matches!(b.add(d, "moto", 100 * MB, 1000), Some(Alert::Warning { used_mb: 700, .. })));
        assert_eq!(b.add(d, "moto", 100 * MB, 1000), None);
        assert!(matches!(b.add(d, "moto", 300 * MB, 1000), Some(Alert::Reached { used_mb: 1100, .. })));
        assert_eq!(b.add(d, "moto", 500 * MB, 1000), None);
    }

    #[test]
    fn jumping_straight_past_100_gives_reached_not_warning() {
        let mut b = Budget::default();
        assert!(matches!(b.add("d", "moto", 2000 * MB, 1000), Some(Alert::Reached { .. })));
        assert_eq!(b.add("d", "moto", MB, 1000), None);
    }

    #[test]
    fn new_day_starts_over_and_networks_are_separate() {
        let mut b = Budget::default();
        b.add("2026-12-09", "moto", 900 * MB, 1000);
        b.add("2026-12-09", "galaxy", 100 * MB, 1000);
        assert_eq!(b.used_mb("galaxy"), 100);
        assert!(matches!(b.add("2026-12-10", "moto", 800 * MB, 1000), Some(Alert::Warning { used_mb: 800, .. })));
        assert_eq!(b.used_mb("galaxy"), 0);
    }

    #[test]
    fn zero_budget_never_alerts() {
        let mut b = Budget::default();
        assert_eq!(b.add("d", "moto", 50_000 * MB, 0), None);
        assert_eq!(b.used_mb("moto"), 50_000);
    }
}
