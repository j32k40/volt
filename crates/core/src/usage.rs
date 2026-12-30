//! Classement selon la fréquence et la récence d'usage.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Un lancement perd la moitié de son poids en 14 jours.
const HALF_LIFE_SECS: f64 = 14.0 * 86_400.0;
const MAX_ENTRIES: usize = 2_000;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Entry {
    weight: f64,
    last: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Usage {
    entries: HashMap<String, Entry>,
}

impl Entry {
    fn at(&self, now: u64) -> f64 {
        // Une horloge reculée ne doit pas gonfler le poids.
        let age = now.saturating_sub(self.last) as f64;
        self.weight * (-age / HALF_LIFE_SECS).exp2()
    }
}

impl Usage {
    pub fn record(&mut self, id: &str, now: u64) {
        let weight = self.weight(id, now) + 1.0;
        self.entries
            .insert(id.to_owned(), Entry { weight, last: now });
        if self.entries.len() > MAX_ENTRIES {
            let oldest = self
                .entries
                .iter()
                .min_by(|a, b| a.1.at(now).total_cmp(&b.1.at(now)))
                .map(|(k, _)| k.clone());
            if let Some(k) = oldest {
                self.entries.remove(&k);
            }
        }
    }

    pub fn weight(&self, id: &str, now: u64) -> f64 {
        self.entries
            .get(id)
            .map(|e| e.at(now))
            .filter(|w| w.is_finite() && *w > 0.0)
            .unwrap_or(0.0)
    }

    /// Score final : la correspondance domine, l'usage départage.
    pub fn rank(&self, match_score: u32, id: &str, now: u64) -> f64 {
        f64::from(match_score) + 40.0 * self.weight(id, now).ln_1p()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DAY: u64 = 86_400;

    #[test]
    fn frequent_beats_rare_and_recent_beats_old() {
        let mut u = Usage::default();
        for _ in 0..5 {
            u.record("a", 100 * DAY);
        }
        u.record("b", 100 * DAY);
        assert!(u.rank(100, "a", 100 * DAY) > u.rank(100, "b", 100 * DAY));
        u.record("c", 200 * DAY);
        assert!(u.weight("c", 200 * DAY) > u.weight("a", 200 * DAY));
    }

    #[test]
    fn half_life_and_clock_going_backwards() {
        let mut u = Usage::default();
        u.record("a", 50 * DAY);
        assert!((u.weight("a", 64 * DAY) - 0.5).abs() < 1e-9);
        assert!((u.weight("a", 0) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn stays_bounded() {
        let mut u = Usage::default();
        for i in 0..(MAX_ENTRIES as u64 + 50) {
            u.record(&format!("x{i}"), i * 60);
        }
        assert_eq!(u.entries.len(), MAX_ENTRIES);
        assert_eq!(u.weight("x0", 0), 0.0);
    }
}
