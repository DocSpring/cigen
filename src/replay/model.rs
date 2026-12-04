//! The skip model: which job runs a pass marker would have skipped.
//!
//! A run is assumed to pass and records its hash. A later run of the same job with the same hash
//! is a hit, and skips, unless the marker has gone unused for longer than the expiry (GitHub's
//! cache evicts entries not accessed for 7 days). A hit refreshes the marker, as a cache read does.

use std::collections::BTreeMap;

pub const GITHUB_EXPIRY_DAYS: u64 = 7;
const SECONDS_PER_DAY: i64 = 86_400;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Outcome {
    Ran,
    Skipped,
}

#[derive(Debug)]
pub struct PassStore {
    expiry_seconds: Option<i64>,
    /// `(job, hash)` → when the marker was last written or read
    last_used: BTreeMap<(String, String), i64>,
}

impl PassStore {
    pub fn new(expiry_days: Option<u64>) -> Self {
        Self {
            expiry_seconds: expiry_days.map(|days| days as i64 * SECONDS_PER_DAY),
            last_used: BTreeMap::new(),
        }
    }

    /// The outcome of running `job` with `hash` at `time`, assuming the run passes.
    pub fn run(&mut self, job: &str, hash: &str, time: i64) -> Outcome {
        let key = (job.to_string(), hash.to_string());
        let alive = self.last_used.get(&key).is_some_and(|&used| {
            // Commit dates can go backwards (rebases); treat that as no time passing.
            let idle = (time - used).max(0);
            self.expiry_seconds.is_none_or(|expiry| idle <= expiry)
        });
        let used = self.last_used.entry(key).or_insert(time);
        *used = (*used).max(time);
        if alive {
            Outcome::Skipped
        } else {
            Outcome::Ran
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = SECONDS_PER_DAY;

    #[test]
    fn the_same_hash_skips_and_a_new_one_runs() {
        let mut store = PassStore::new(None);
        assert_eq!(store.run("test", "a", 0), Outcome::Ran);
        assert_eq!(store.run("test", "a", DAY), Outcome::Skipped);
        assert_eq!(store.run("test", "b", DAY), Outcome::Ran);
        assert_eq!(
            store.run("lint", "a", DAY),
            Outcome::Ran,
            "markers are per job"
        );
    }

    #[test]
    fn a_marker_expires_after_seven_idle_days_and_a_hit_refreshes_it() {
        let mut store = PassStore::new(Some(GITHUB_EXPIRY_DAYS));
        assert_eq!(store.run("test", "a", 0), Outcome::Ran);
        assert_eq!(
            store.run("test", "a", 7 * DAY),
            Outcome::Skipped,
            "exactly 7 days"
        );
        assert_eq!(
            store.run("test", "a", 14 * DAY),
            Outcome::Skipped,
            "refreshed at day 7"
        );
        assert_eq!(
            store.run("test", "a", 21 * DAY + 1),
            Outcome::Ran,
            "idle too long"
        );
    }

    #[test]
    fn a_date_that_goes_backwards_counts_as_no_time() {
        let mut store = PassStore::new(Some(GITHUB_EXPIRY_DAYS));
        assert_eq!(store.run("test", "a", 10 * DAY), Outcome::Ran);
        assert_eq!(store.run("test", "a", 2 * DAY), Outcome::Skipped);
        assert_eq!(
            store.run("test", "a", 17 * DAY),
            Outcome::Skipped,
            "last used day 10"
        );
    }
}
