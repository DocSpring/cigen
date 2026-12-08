//! The run artifacts each attempt uploaded, in the simulator's record.

use super::Db;
use anyhow::Result;
use rusqlite::params;

impl Db {
    pub fn insert_artifact(&self, run_id: i64, attempt: u32, name: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO artifacts (run_id, attempt, name) VALUES (?1, ?2, ?3)",
            params![run_id, attempt, name],
        )?;
        Ok(())
    }

    /// Every artifact name the run uploaded up to `attempt`, each with the latest attempt that
    /// did, by name.
    pub fn artifacts(&self, run_id: i64, attempt: u32) -> Result<Vec<(String, u32)>> {
        let mut statement = self.conn.prepare(
            "SELECT name, MAX(attempt) FROM artifacts WHERE run_id = ?1 AND attempt <= ?2 \
             GROUP BY name ORDER BY name",
        )?;
        let rows = statement.query_map(params![run_id, attempt], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Deletes every attempt's artifact named `name` from the run, as its expiry or a deletion
    /// does, and says how many it deleted.
    pub fn delete_artifact(&self, run_id: i64, name: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM artifacts WHERE run_id = ?1 AND name = ?2",
            params![run_id, name],
        )?)
    }

    /// The latest attempt of the run, up to `attempt`, that uploaded an artifact named `name`.
    pub fn artifact_attempt(&self, run_id: i64, attempt: u32, name: &str) -> Result<Option<u32>> {
        Ok(self.conn.query_row(
            "SELECT MAX(attempt) FROM artifacts WHERE run_id = ?1 AND attempt <= ?2 AND name = ?3",
            params![run_id, attempt, name],
            |row| row.get(0),
        )?)
    }
}
