//! The SQLite record of everything a simulator runs: runs, jobs, steps, cache traffic and
//! artifacts. Tests assert on the reports built from it; a person debugging a failure can
//! open the file with `sqlite3`.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS runs (
    id INTEGER PRIMARY KEY,
    workflow TEXT NOT NULL,
    event TEXT NOT NULL,
    git_ref TEXT NOT NULL,
    sha TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    conclusion TEXT
);
CREATE TABLE IF NOT EXISTS jobs (
    id INTEGER PRIMARY KEY,
    run_id INTEGER NOT NULL REFERENCES runs(id),
    attempt INTEGER NOT NULL,
    job_id TEXT NOT NULL,
    result TEXT
);
CREATE TABLE IF NOT EXISTS steps (
    id INTEGER PRIMARY KEY,
    job_row INTEGER NOT NULL REFERENCES jobs(id),
    position INTEGER NOT NULL,
    name TEXT NOT NULL,
    outcome TEXT NOT NULL,
    conclusion TEXT NOT NULL,
    log TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS cache_entries (
    id INTEGER PRIMARY KEY,
    cache_key TEXT NOT NULL,
    version TEXT NOT NULL,
    scope TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    last_accessed_at INTEGER NOT NULL,
    evicted_at INTEGER
);
CREATE TABLE IF NOT EXISTS cache_events (
    id INTEGER PRIMARY KEY,
    job_row INTEGER NOT NULL REFERENCES jobs(id),
    action TEXT NOT NULL,
    cache_key TEXT NOT NULL,
    matched_key TEXT,
    scope TEXT,
    result TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS artifacts (
    id INTEGER PRIMARY KEY,
    run_id INTEGER NOT NULL REFERENCES runs(id),
    attempt INTEGER NOT NULL,
    name TEXT NOT NULL,
    UNIQUE (run_id, attempt, name)
);
";

/// A cache entry visible to a lookup.
#[derive(Debug, Clone)]
pub struct CacheEntry {
    pub id: i64,
    pub key: String,
    pub scope: String,
}

/// One cache action, as recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheEvent {
    pub action: String,
    pub key: String,
    pub matched_key: Option<String>,
    pub scope: Option<String>,
    pub result: String,
}

pub struct Db {
    conn: Connection,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self { conn })
    }

    pub fn start_run(
        &self,
        workflow: &str,
        event: &str,
        git_ref: &str,
        sha: &str,
        now: i64,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO runs (workflow, event, git_ref, sha, started_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![workflow, event, git_ref, sha, now],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn finish_run(&self, run_id: i64, conclusion: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE runs SET conclusion = ?1 WHERE id = ?2",
            params![conclusion, run_id],
        )?;
        Ok(())
    }

    pub fn start_job(&self, run_id: i64, attempt: u32, job_id: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO jobs (run_id, attempt, job_id) VALUES (?1, ?2, ?3)",
            params![run_id, attempt, job_id],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn finish_job(&self, job_row: i64, result: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE jobs SET result = ?1 WHERE id = ?2",
            params![result, job_row],
        )?;
        Ok(())
    }

    pub fn record_step(
        &self,
        job_row: i64,
        position: usize,
        name: &str,
        outcome: &str,
        conclusion: &str,
        log: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO steps (job_row, position, name, outcome, conclusion, log) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![job_row, position as i64, name, outcome, conclusion, log],
        )?;
        Ok(())
    }

    /// Marks entries not used for `max_idle` seconds as evicted, as GitHub does after 7 days.
    pub fn evict_idle_cache_entries(&self, now: i64, max_idle: i64) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE cache_entries SET evicted_at = ?1 WHERE evicted_at IS NULL AND last_accessed_at <= ?2",
            params![now, now - max_idle],
        )?)
    }

    /// Marks entries in `scope` saved `max_age` seconds ago or earlier as evicted, as CircleCI
    /// does 15 days after a save.
    pub fn expire_cache_entries(&self, scope: &str, now: i64, max_age: i64) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE cache_entries SET evicted_at = ?1
             WHERE evicted_at IS NULL AND scope = ?2 AND created_at <= ?3",
            params![now, scope, now - max_age],
        )?)
    }

    pub fn find_exact_cache_entry(
        &self,
        key: &str,
        version: &str,
        scope: &str,
    ) -> Result<Option<CacheEntry>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, cache_key, scope FROM cache_entries
                 WHERE evicted_at IS NULL AND cache_key = ?1 AND version = ?2 AND scope = ?3",
                params![key, version, scope],
                |row| {
                    Ok(CacheEntry {
                        id: row.get(0)?,
                        key: row.get(1)?,
                        scope: row.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    /// The newest entry in `scope` whose key starts with `prefix`.
    pub fn find_prefix_cache_entry(
        &self,
        prefix: &str,
        version: &str,
        scope: &str,
    ) -> Result<Option<CacheEntry>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, cache_key, scope FROM cache_entries
                 WHERE evicted_at IS NULL AND version = ?1 AND scope = ?2
                   AND substr(cache_key, 1, length(?3)) = ?3
                 ORDER BY created_at DESC, id DESC LIMIT 1",
                params![version, scope, prefix],
                |row| {
                    Ok(CacheEntry {
                        id: row.get(0)?,
                        key: row.get(1)?,
                        scope: row.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    /// Marks every live entry whose key starts with `prefix` as evicted.
    pub fn evict_cache_entries_with_prefix(&self, prefix: &str, now: i64) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE cache_entries SET evicted_at = ?1
             WHERE evicted_at IS NULL AND substr(cache_key, 1, length(?2)) = ?2",
            params![now, prefix],
        )?)
    }

    /// The ids of the live entries whose keys start with `prefix`.
    pub fn cache_entry_ids_with_prefix(&self, prefix: &str) -> Result<Vec<i64>> {
        let mut statement = self.conn.prepare(
            "SELECT id FROM cache_entries
             WHERE evicted_at IS NULL AND substr(cache_key, 1, length(?1)) = ?1 ORDER BY id",
        )?;
        let ids = statement.query_map(params![prefix], |row| row.get(0))?;
        Ok(ids.collect::<rusqlite::Result<Vec<i64>>>()?)
    }

    pub fn touch_cache_entry(&self, id: i64, now: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE cache_entries SET last_accessed_at = ?1 WHERE id = ?2",
            params![now, id],
        )?;
        Ok(())
    }

    pub fn insert_cache_entry(
        &self,
        key: &str,
        version: &str,
        scope: &str,
        now: i64,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO cache_entries (cache_key, version, scope, created_at, last_accessed_at)
             VALUES (?1, ?2, ?3, ?4, ?4)",
            params![key, version, scope, now],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn record_cache_event(&self, job_row: i64, event: &CacheEvent) -> Result<()> {
        self.conn.execute(
            "INSERT INTO cache_events (job_row, action, cache_key, matched_key, scope, result)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                job_row,
                event.action,
                event.key,
                event.matched_key,
                event.scope,
                event.result
            ],
        )?;
        Ok(())
    }

    pub fn cache_events(&self, job_row: i64) -> Result<Vec<CacheEvent>> {
        let mut statement = self.conn.prepare(
            "SELECT action, cache_key, matched_key, scope, result FROM cache_events WHERE job_row = ?1 ORDER BY id",
        )?;
        let rows = statement.query_map(params![job_row], |row| {
            Ok(CacheEvent {
                action: row.get(0)?,
                key: row.get(1)?,
                matched_key: row.get(2)?,
                scope: row.get(3)?,
                result: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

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
