//! Changing the Actions cache or a run's artifacts from a test, as GitHub can between two jobs
//! of a run: an evicted entry, a deleted or expired artifact, an entry saved without what a test
//! needs it to lack.

use crate::db::Db;
use crate::sim::Simulator;
use anyhow::{Result, bail};
use std::path::PathBuf;

/// What happens just before a job of the next run starts.
#[derive(Debug, Clone)]
pub(crate) struct BeforeJob {
    pub job: String,
    change: Change,
}

#[derive(Debug, Clone)]
enum Change {
    /// Evict every cache entry whose key starts with this.
    Evict(String),
    /// Delete the run's artifact of this name, every attempt's.
    DeleteArtifact(String),
}

impl BeforeJob {
    pub(crate) fn apply(&self, db: &Db, run_id: i64, now: i64) -> Result<()> {
        match &self.change {
            Change::Evict(prefix) => {
                db.evict_cache_entries_with_prefix(prefix, now)?;
            }
            Change::DeleteArtifact(name) => {
                if db.delete_artifact(run_id, name)? == 0 {
                    bail!(
                        "the run has no artifact `{name}` to delete before job `{}`",
                        self.job
                    );
                }
            }
        }
        Ok(())
    }
}

impl Simulator {
    /// In the next run, evicts every cache entry whose key starts with `prefix` just before job
    /// `job` starts: as GitHub may between a planner's lookup and a later job's restore.
    pub fn evict_cache_before(&mut self, job: &str, prefix: &str) -> &mut Self {
        self.before_job = Some(BeforeJob {
            job: job.to_string(),
            change: Change::Evict(prefix.to_string()),
        });
        self
    }

    /// In the next run, deletes the run's artifact `name` just before job `job` starts: as its
    /// expiry, or someone deleting it, would.
    pub fn delete_artifact_before(&mut self, job: &str, name: &str) -> &mut Self {
        self.before_job = Some(BeforeJob {
            job: job.to_string(),
            change: Change::DeleteArtifact(name.to_string()),
        });
        self
    }

    /// Evicts every cache entry whose key starts with `prefix` now, and says how many.
    pub fn evict_cache_entries(&mut self, prefix: &str) -> Result<usize> {
        self.db.evict_cache_entries_with_prefix(prefix, self.now)
    }

    /// Where the newest live entry whose key starts with `prefix` stores its path at `index` (in
    /// the order the save listed its paths), for a test to change what the entry holds.
    pub fn cached_copy(&self, prefix: &str, index: usize) -> Result<PathBuf> {
        let ids = self.db.cache_entry_ids_with_prefix(prefix)?;
        let Some(id) = ids.last() else {
            bail!("no cache entry's key starts with `{prefix}`");
        };
        Ok(self.cache_dir.join(id.to_string()).join(index.to_string()))
    }
}
