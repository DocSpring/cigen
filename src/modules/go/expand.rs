//! The steps the go module adds on GitHub Actions.
//!
//! `actions/setup-go` installs the exact Go release the hash step resolved the version to
//! (`go_release_<digest of path>`), as the `python` module's setup-python does. Without a hash
//! step, or when the version couldn't be resolved (the hash is then used once, so the job runs),
//! it gets the version as written, or the file it's in.
//!
//! The module cache (`GOMODCACHE`) and the build cache (`GOCACHE`) live in one folder under the
//! runner's temporary directory, restored under a key naming the OS, the architecture, the Go
//! that runs and the `go.sum` files. The build cache only fills while the job's own steps build
//! and test, so the save comes after them, unlike the python module's, which saves right after
//! the install; like it, the save runs only on a miss, only when the steps passed, and only by a
//! trigger that runs its own ref's code (`cigen::github_events`). setup-go's own cache saves
//! under other triggers too, so it stays off.
use super::Go;
use crate::github_events::recording_event;
use crate::hashing::floating::release_output;
use crate::modules::Expansion;
use crate::modules::steps::{
    CACHE_RESTORE, CACHE_SAVE, cache_with, run, step_id, uses, with_condition, with_id,
};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// `actions/setup-go`, pinned.
pub const SETUP_GO: &str = crate::actions::SETUP_GO;

impl Go {
    pub(super) fn github(&self) -> Expansion {
        let go_id = step_id("go", &self.path);
        let mut before = vec![with_id(
            uses("Set up Go", SETUP_GO, self.setup_go()),
            &go_id,
        )];
        let mut after = Vec::new();
        let restore = step_id("go_cache", &self.path);
        let dir = format!("${{{{ runner.temp }}}}/cigen-{restore}");
        let prefix = format!(
            "go-v1-${{{{ runner.os }}}}-${{{{ runner.arch }}}}-${{{{ steps.{go_id}.outputs.go-version }}}}-"
        );
        let key = format!("{prefix}${{{{ hashFiles({}) }}}}", self.sum_files());
        if self.cache {
            before.push(run(
                "Configure the Go caches",
                format!(
                    "echo \"GOMODCACHE=$RUNNER_TEMP/cigen-{restore}/mod\" >> \"$GITHUB_ENV\"\n\
                     echo \"GOCACHE=$RUNNER_TEMP/cigen-{restore}/build\" >> \"$GITHUB_ENV\"\n"
                ),
            ));
            before.push(with_id(
                uses(
                    "Restore the Go caches",
                    CACHE_RESTORE,
                    cache_with(&dir, key.clone(), Some(prefix)),
                ),
                &restore,
            ));
        }
        if !self.test_cache {
            // The go command reruns a cached test only when the files and variables it saw the
            // test read change; a replayed result would pass a test whose outcome hangs on
            // anything else (a service, a tool on PATH, a file a subprocess reads). The cache
            // may be the restored one, or with `cache: false` Go's default, which a self-hosted
            // runner keeps from job to job. `go clean -testcache` expires every result saved
            // before now; the build cache itself stays, and a cache that isn't there yet (or
            // `GOCACHE=off`) is fine. It needs no module, so the job's `GOFLAGS` (`-modfile`)
            // and `GOWORK`, either of which could fail it, are cleared for it.
            before.push(run(
                "Expire earlier Go test results",
                "GOFLAGS='' GOWORK=off go clean -testcache\n",
            ));
        }
        if self.install {
            before.push(run("Download Go modules", self.in_dir("go mod download")));
        }
        if self.cache {
            let save = format!(
                "{} && steps.{restore}.outputs.cache-hit != 'true'",
                recording_event()
            );
            after.push(with_condition(
                uses(
                    "Save the Go caches",
                    CACHE_SAVE,
                    cache_with(&dir, key, None),
                ),
                &save,
            ));
        }
        Expansion {
            before,
            after,
            ..Default::default()
        }
    }

    /// setup-go's inputs: the release the hash step resolved, else the version as written, or
    /// the file it's in (setup-go reads `.go-version`, `go.mod` and `go.work` itself); and its
    /// own cache off.
    fn setup_go(&self) -> BTreeMap<String, Value> {
        let mut with = BTreeMap::new();
        let output = self
            .hashed
            .then(|| release_output("go_release", &self.path));
        match (&output, &self.version.file) {
            (Some(output), Some(file)) => {
                // setup-go reads the file only when `go-version` is empty.
                with.insert(
                    "go-version".to_string(),
                    Value::from(format!("${{{{ steps.compute_hash.outputs.{output} }}}}")),
                );
                with.insert(
                    "go-version-file".to_string(),
                    Value::from(format!(
                        "${{{{ steps.compute_hash.outputs.{output} == '' && '{}' || '' }}}}",
                        file.replace('\'', "''")
                    )),
                );
            }
            (None, Some(file)) => {
                with.insert("go-version-file".to_string(), Value::from(file.clone()));
            }
            (Some(output), None) => {
                with.insert(
                    "go-version".to_string(),
                    Value::from(format!(
                        "${{{{ steps.compute_hash.outputs.{output} || '{}' }}}}",
                        self.version.spec.replace('\'', "''")
                    )),
                );
            }
            (None, None) => {
                with.insert(
                    "go-version".to_string(),
                    Value::from(self.version.spec.clone()),
                );
            }
        }
        // Where setup-go gets a line as written, it takes any match in the runner's tool cache,
        // which gets new releases late: it must look for the newest.
        with.insert("check-latest".to_string(), Value::from(true));
        with.insert("cache".to_string(), Value::from(false));
        with
    }

    /// The `go.sum` files the cache key covers, quoted for `hashFiles`.
    fn sum_files(&self) -> String {
        self.sums
            .iter()
            .map(|file| format!("'{}'", file.replace('\'', "''")))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn in_dir(&self, command: &str) -> String {
        if self.path == "." {
            format!("{command}\n")
        } else {
            format!("cd {} && {command}\n", self.path)
        }
    }
}
