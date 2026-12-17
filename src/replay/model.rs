//! The skip model: which job runs a pass marker would have skipped.
//!
//! A run is assumed to pass and records its hash. A later run of the same job with the same hash
//! is a hit, and skips, unless the marker has gone unused for longer than the expiry (GitHub's
//! cache evicts entries not accessed for 7 days). A hit refreshes the marker, as a cache read does.
//! CircleCI's cache keeps an entry for a set time after it's saved (15 days unless the
//! organization changes it), and neither a hit nor a second save under the same key renews it
//! ([`PassStore::saved_once`]).

use std::collections::BTreeMap;

pub const GITHUB_EXPIRY_DAYS: u64 = 7;
pub const CIRCLECI_EXPIRY_DAYS: u64 = 15;
const SECONDS_PER_DAY: i64 = 86_400;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Outcome {
    Ran,
    Skipped,
}

#[derive(Debug)]
pub struct PassStore {
    expiry_seconds: Option<i64>,
    /// Whether a hit or a new record renews a marker (GitHub's cache), or it lasts from when it
    /// was first saved (CircleCI's)
    renews: bool,
    /// `(job, hash)` → when the marker was last written or read, or, when markers don't renew,
    /// when it was saved
    last_used: BTreeMap<(String, String), i64>,
}

impl PassStore {
    pub fn new(expiry_days: Option<u64>) -> Self {
        Self {
            expiry_seconds: expiry_days.map(|days| days as i64 * SECONDS_PER_DAY),
            renews: true,
            last_used: BTreeMap::new(),
        }
    }

    /// A store whose markers last `expiry_days` from when they're saved, as CircleCI's cache
    /// keeps an entry: a hit doesn't renew one, and a save under a key that's still there
    /// writes nothing.
    pub fn saved_once(expiry_days: Option<u64>) -> Self {
        Self {
            renews: false,
            ..Self::new(expiry_days)
        }
    }

    fn expired(&self, since: i64, time: i64) -> bool {
        // Commit dates can go backwards (rebases); treat that as no time passing.
        let idle = (time - since).max(0);
        self.expiry_seconds.is_some_and(|expiry| idle > expiry)
    }

    /// The outcome of running `job` with `hash` at `time`, assuming the run passes and records.
    #[cfg(test)]
    pub fn run(&mut self, job: &str, hash: &str, time: i64) -> Outcome {
        let outcome = self.lookup(job, hash, time);
        if outcome == Outcome::Ran {
            self.record(job, hash, time);
        }
        outcome
    }

    /// Whether `job` with `hash` skips at `time`: a hit refreshes its marker. A run that misses
    /// records nothing yet: it does when it passes and may record ([`Self::record`]).
    pub fn lookup(&mut self, job: &str, hash: &str, time: i64) -> Outcome {
        let key = (job.to_string(), hash.to_string());
        let Some(&used) = self.last_used.get(&key) else {
            return Outcome::Ran;
        };
        if self.expired(used, time) {
            return Outcome::Ran;
        }
        if self.renews {
            self.last_used.insert(key, used.max(time));
        }
        Outcome::Skipped
    }

    /// Records a pass of `job` with `hash` at `time`. Where markers don't renew, only a missing
    /// or expired one is saved again.
    pub fn record(&mut self, job: &str, hash: &str, time: i64) {
        let key = (job.to_string(), hash.to_string());
        match self.last_used.get(&key).copied() {
            Some(saved) if !self.renews && !self.expired(saved, time) => {}
            Some(used) => {
                self.last_used.insert(key, used.max(time));
            }
            None => {
                self.last_used.insert(key, time);
            }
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
    fn a_circleci_marker_lasts_from_its_save_whatever_hits_it() {
        let mut store = PassStore::saved_once(Some(CIRCLECI_EXPIRY_DAYS));
        assert_eq!(store.run("test", "a", 0), Outcome::Ran);
        assert_eq!(store.run("test", "a", 10 * DAY), Outcome::Skipped);
        store.record("test", "a", 12 * DAY);
        assert_eq!(
            store.run("test", "a", 15 * DAY),
            Outcome::Skipped,
            "exactly 15 days after the save"
        );
        assert_eq!(
            store.run("test", "a", 15 * DAY + 1),
            Outcome::Ran,
            "neither the hit at day 10 nor the save at day 12 renewed it"
        );
        assert_eq!(
            store.run("test", "a", 20 * DAY),
            Outcome::Skipped,
            "the run at day 15 saved it again"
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
