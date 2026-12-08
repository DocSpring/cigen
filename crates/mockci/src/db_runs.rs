//! The record's runs as the Actions API lists them: a fork's runs, a run being re-run, and
//! expired artifacts.

use crate::db::Db;
use anyhow::Result;
use rusqlite::params;

impl Db {
    /// Marks a run as a fork's pull request: the API lists the fork as its `head_repository`.
    pub fn mark_fork(&self, run_id: i64) -> Result<()> {
        self.conn
            .execute("UPDATE runs SET fork = 1 WHERE id = ?1", params![run_id])?;
        Ok(())
    }

    /// A re-run's attempt has started: the run is in progress again, with no conclusion.
    pub fn reopen_run(&self, run_id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE runs SET conclusion = NULL WHERE id = ?1",
            params![run_id],
        )?;
        Ok(())
    }

    /// Forgets every artifact the run uploaded, as their retention ending does.
    pub fn expire_artifacts(&self, run_id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM artifacts WHERE run_id = ?1", params![run_id])?;
        Ok(())
    }
}
