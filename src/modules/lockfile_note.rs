//! A note for a module whose package manager has no lockfile to read (#342). The package manager
//! then picks the dependencies' versions when the job runs, the newest its manifest allows, and
//! no hash covers that choice: a job that passed skips on later commits, though a dependency's
//! new release would change what it builds. `validate` gives the note once per lockfile, naming
//! the jobs, and `explain` gives it beside the lockfile's input line. Only a note: neither the
//! hash nor the skip changes.

use super::missing_lockfiles;
use super::paths::{anchored, dirs_up};
use crate::schema::CigenConfig;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::Path;

/// The warnings' code, stable for `--format json`.
pub const CODE: &str = "lockfile_missing";

thread_local! {
    static CHECKS: Cell<usize> = const { Cell::new(0) };
}

/// How many times this thread has looked for a lockfile, so a test can show hashing never does.
#[doc(hidden)]
pub fn checks() -> usize {
    CHECKS.with(Cell::get)
}

/// A lockfile a module's package manager would read, which the project doesn't have.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct MissingLockfile {
    /// The lockfile's name (`Cargo.lock`)
    pub lockfile: String,
    /// The module's `path`, relative to the project root
    pub path: String,
    /// The package manager would also read it from a folder above `path` (a workspace root)
    pub searched_up: bool,
    /// The package manager, which picks the versions (`cargo`)
    pub tool: String,
}

impl MissingLockfile {
    /// None when one of `lockfiles` is in `path`, or with `searched_up` in a folder above it.
    /// The first of `lockfiles` names the note.
    pub fn unless_found(
        root: &Path,
        path: &str,
        lockfiles: &[&str],
        searched_up: bool,
        tool: &str,
    ) -> Option<Self> {
        let dirs = if searched_up {
            dirs_up(path)
        } else {
            vec![path.to_string()]
        };
        CHECKS.with(|checks| checks.set(checks.get() + 1));
        // As hashing lists the lockfile: in git only a tracked one counts, so a gitignored
        // `Cargo.lock` on a developer's machine, which CI's checkout won't have, is missing. A
        // listing that fails stays quiet.
        let found = dirs.iter().any(|dir| {
            lockfiles.iter().any(|lockfile| {
                crate::pathspec::list_derived(root, &anchored(dir, lockfile))
                    .map_or(true, |files| !files.is_empty())
            })
        });
        (!found).then(|| Self {
            lockfile: lockfiles[0].to_string(),
            path: path.to_string(),
            searched_up,
            tool: tool.to_string(),
        })
    }

    /// The input pattern the module derives for it in its `path` (`/Cargo.lock` at the root).
    pub fn pattern(&self) -> String {
        anchored(&self.path, &self.lockfile)
    }

    /// The note, for `explain`.
    pub fn note(&self) -> String {
        self.note_for(None)
    }

    fn note_for(&self, jobs: Option<&[&str]>) -> String {
        let place = match (self.path.as_str(), self.searched_up) {
            (".", _) => "at the project root".to_string(),
            (path, true) => format!("in `{path}` or a folder above it"),
            (path, false) => format!("in `{path}`"),
        };
        let jobs = match jobs {
            Some([job]) => format!(" (job `{job}`)"),
            Some(jobs) => format!(" (jobs {})", quoted(jobs)),
            None => String::new(),
        };
        format!(
            "no `{}` {place}{jobs}: {} picks the dependencies' versions when the job runs, and no \
             hash covers them, so a job that passed can skip after a dependency's new release. \
             Commit the lockfile, or rely on a scheduled run (`triggers: schedules`), which runs \
             every job",
            self.lockfile, self.tool
        )
    }
}

/// One warning per missing lockfile, naming the jobs whose modules would read it, in order of
/// lockfile. A job whose modules don't load has its own error, so it's left out here.
pub fn warnings(config: &CigenConfig, root: &Path) -> Vec<String> {
    let mut jobs: BTreeMap<MissingLockfile, Vec<&str>> = BTreeMap::new();
    for job_id in config.jobs.keys() {
        for missing in missing_lockfiles(config, job_id, root).unwrap_or_default() {
            jobs.entry(missing).or_default().push(job_id);
        }
    }
    jobs.iter()
        .map(|(missing, jobs)| missing.note_for(Some(jobs)))
        .collect()
}

fn quoted(names: &[&str]) -> String {
    let names: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.join(""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn missing(path: &str, searched_up: bool) -> MissingLockfile {
        MissingLockfile {
            lockfile: "Cargo.lock".to_string(),
            path: path.to_string(),
            searched_up,
            tool: "cargo".to_string(),
        }
    }

    #[test]
    fn the_note_says_where_and_what_to_do() {
        assert_eq!(
            missing(".", true).note(),
            "no `Cargo.lock` at the project root: cargo picks the dependencies' versions when the \
             job runs, and no hash covers them, so a job that passed can skip after a dependency's \
             new release. Commit the lockfile, or rely on a scheduled run (`triggers: schedules`), \
             which runs every job"
        );
        assert!(
            missing("crates/a", true)
                .note()
                .starts_with("no `Cargo.lock` in `crates/a` or a folder above it: ")
        );
        assert!(
            missing("api", false)
                .note()
                .starts_with("no `Cargo.lock` in `api`: ")
        );
        let jobs = missing(".", true).note_for(Some(&["a", "b", "c"]));
        assert!(
            jobs.starts_with("no `Cargo.lock` at the project root (jobs `a`, `b` and `c`): "),
            "{jobs}"
        );
    }

    #[test]
    fn a_lockfile_above_counts_only_where_the_tool_looks_up() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("crates/a")).unwrap();
        std::fs::write(dir.path().join("Cargo.lock"), "").unwrap();
        let lock = &["Cargo.lock"];
        assert_eq!(
            MissingLockfile::unless_found(dir.path(), "crates/a", lock, true, "cargo"),
            None
        );
        assert_eq!(
            MissingLockfile::unless_found(dir.path(), "crates/a", lock, false, "cargo"),
            Some(missing("crates/a", false))
        );
    }
}
