//! The steps the deno module adds on GitHub Actions.
//!
//! `denoland/setup-deno` installs the exact Deno release the hash step resolved the version to
//! (`deno_release_<digest of path>`), as the go module's setup-go does. Without a hash step, or
//! when the version couldn't be resolved (the hash is then used once, so the job runs), it gets
//! the version as written, which setup-deno reads the same way (`semver.validRange`). Deno runs
//! on Linux, macOS and Windows runners alike, so no step has an OS condition.
//!
//! `DENO_DIR` lives in a folder under the runner's temporary directory, restored under a key
//! naming the OS, the architecture, the Deno that runs and the key files (`deno.lock`, else
//! `deno.json` and `deno.jsonc`). Deno fills it while the job's own steps run, so the save comes
//! after them, only on a miss, only when the steps passed, and only by a trigger that runs its
//! own ref's code (`cigen::github_events`), as the go module's caches do. setup-deno's own cache
//! saves under other triggers too, so it stays off.
use super::Deno;
use crate::github_events::recording_event;
use crate::hashing::floating::release_output;
use crate::modules::Expansion;
use crate::modules::steps::{
    CACHE_RESTORE, CACHE_SAVE, cache_with, run, step_id, uses, with_condition, with_id,
};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// `denoland/setup-deno`, pinned.
pub const SETUP_DENO: &str = crate::actions::SETUP_DENO;

impl Deno {
    pub(super) fn github(&self) -> Expansion {
        let deno_id = step_id("deno", &self.path);
        let mut before = vec![with_id(
            uses("Set up Deno", SETUP_DENO, self.setup_deno()),
            &deno_id,
        )];
        let mut after = Vec::new();
        if !self.key_files.is_empty() {
            let restore = step_id("deno_cache", &self.path);
            let dir = format!("${{{{ runner.temp }}}}/cigen-{restore}");
            let prefix = format!(
                "deno-v1-${{{{ runner.os }}}}-${{{{ runner.arch }}}}-${{{{ steps.{deno_id}.outputs.deno-version }}}}-"
            );
            let key = format!("{prefix}${{{{ hashFiles({}) }}}}", self.quoted_key_files());
            before.push(run(
                "Configure the Deno cache",
                format!("echo \"DENO_DIR=$RUNNER_TEMP/cigen-{restore}\" >> \"$GITHUB_ENV\"\n"),
            ));
            before.push(with_id(
                uses(
                    "Restore the Deno cache",
                    CACHE_RESTORE,
                    cache_with(&dir, key.clone(), Some(prefix)),
                ),
                &restore,
            ));
            let save = format!(
                "{} && steps.{restore}.outputs.cache-hit != 'true'",
                recording_event()
            );
            after.push(with_condition(
                uses(
                    "Save the Deno cache",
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

    /// setup-deno's inputs: the release the hash step resolved, else the version as written; and
    /// its own cache off.
    fn setup_deno(&self) -> BTreeMap<String, Value> {
        let spec = self.version.spec.replace('\'', "''");
        let version = if self.hashed {
            let output = release_output("deno_release", &self.path);
            format!("${{{{ steps.compute_hash.outputs.{output} || '{spec}' }}}}")
        } else {
            self.version.spec.clone()
        };
        let mut with = BTreeMap::new();
        with.insert("deno-version".to_string(), Value::from(version));
        with.insert("cache".to_string(), Value::from(false));
        with
    }

    /// The key files, quoted for `hashFiles`.
    fn quoted_key_files(&self) -> String {
        self.key_files
            .iter()
            .map(|file| format!("'{}'", file.replace('\'', "''")))
            .collect::<Vec<_>>()
            .join(", ")
    }
}
