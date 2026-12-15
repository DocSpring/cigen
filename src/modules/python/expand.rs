//! The steps the python module adds on GitHub Actions.
//!
//! `actions/setup-python` installs the exact Python release the hash step resolved the version
//! to (`python_release_<digest of path>`), as the `node` module's setup-node does; with uv,
//! `astral-sh/setup-uv` installs the uv release it resolved (`uv_release_…`) and points uv at
//! that Python (`UV_PYTHON`). Without a hash step, or when the version couldn't be resolved (the
//! hash is then used once, so the job runs), the setup actions get the version as written, or
//! the file it's in.
//!
//! The download cache (`UV_CACHE_DIR`, `PIP_CACHE_DIR`) is restored under a key naming the OS, the
//! Python that runs and the lockfile, and saved right after the install, before the job's own steps
//! can change it, only on `save_branch` (the repository's default branch unless set) and only by a
//! trigger that runs its own ref's code (`cigen::github_events`), as the ruby module's gem cache
//! is: other refs restore `save_branch`'s downloads (`modules::save_branch`). setup-uv's and
//! setup-python's own caches save on every ref and under other triggers too, so they stay off.
use super::{Manager, Python};
use crate::hashing::floating::release_output;
use crate::modules::Expansion;
use crate::modules::steps::{
    CACHE_RESTORE, CACHE_SAVE, cache_with, run, step_id, uses, with_condition, with_id,
};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// `actions/setup-python` v7.1.0.
pub const SETUP_PYTHON: &str = crate::actions::SETUP_PYTHON;
/// `astral-sh/setup-uv` v10.4.2.
pub const SETUP_UV: &str = crate::actions::SETUP_UV;

impl Python {
    pub(super) fn github(&self) -> Expansion {
        let python_id = step_id("python", &self.path);
        let mut before = vec![with_id(
            uses("Set up Python", SETUP_PYTHON, self.setup_python()),
            &python_id,
        )];
        if let Some(uv) = &self.uv {
            let mut with = BTreeMap::new();
            with.insert(
                "version".to_string(),
                Value::from(self.release("uv_release", &uv.spec)),
            );
            // setup-python's version output for PyPy (`pypy3.11.13-v7.3.20`) is a name uv can't
            // read, so uv gets the interpreter's path instead (#783).
            let output = if self.version.spec.trim().starts_with("pypy") {
                "python-path"
            } else {
                "python-version"
            };
            with.insert(
                "python-version".to_string(),
                Value::from(format!("${{{{ steps.{python_id}.outputs.{output} }}}}")),
            );
            with.insert("enable-cache".to_string(), Value::from(false));
            if self.path != "." {
                with.insert(
                    "working-directory".to_string(),
                    Value::from(self.path.clone()),
                );
            }
            before.push(uses("Set up uv", SETUP_UV, with));
        }
        if !self.install {
            return Expansion {
                before,
                ..Default::default()
            };
        }
        let restore = step_id("python_cache", &self.path);
        let dir = format!("${{{{ runner.temp }}}}/cigen-{restore}");
        let manager = self.manager.name();
        let prefix = format!(
            "python-v1-${{{{ runner.os }}}}-${{{{ runner.arch }}}}-{manager}-${{{{ steps.{python_id}.outputs.python-version }}}}-"
        );
        let key = format!("{prefix}${{{{ hashFiles({}) }}}}", self.lock_files());
        if self.cache {
            let variable = match self.manager {
                Manager::Uv => "UV_CACHE_DIR",
                Manager::Pip => "PIP_CACHE_DIR",
            };
            before.push(run(
                "Configure the Python cache",
                format!("echo \"{variable}=$RUNNER_TEMP/cigen-{restore}\" >> \"$GITHUB_ENV\"\n"),
            ));
            before.push(with_id(
                uses(
                    "Restore Python downloads",
                    CACHE_RESTORE,
                    cache_with(&dir, key.clone(), Some(prefix)),
                ),
                &restore,
            ));
        }
        before.push(run(
            "Install Python dependencies",
            self.in_dir(&self.install_command()),
        ));
        if self.cache {
            let save = format!(
                "{} && steps.{restore}.outputs.cache-hit != 'true'",
                self.save_branch.github_condition()
            );
            if self.manager == Manager::Uv {
                // Keeps what's worth caching in CI: wheels uv built, not ones it downloaded.
                before.push(with_condition(
                    run("Prune the uv cache", "uv cache prune --ci\n"),
                    &save,
                ));
            }
            before.push(with_condition(
                uses(
                    "Save Python downloads",
                    CACHE_SAVE,
                    cache_with(&dir, key, None),
                ),
                &save,
            ));
        }
        Expansion {
            before,
            ..Default::default()
        }
    }

    /// setup-python's inputs: the release the hash step resolved, else the version as written,
    /// or the file it's in (setup-python reads `.python-version` and `requires-python` itself).
    fn setup_python(&self) -> BTreeMap<String, Value> {
        let mut with = BTreeMap::new();
        let file = self.version.file.clone();
        let output = self
            .hashed
            .then(|| release_output("python_release", &self.path));
        match (&output, &file) {
            (Some(output), Some(file)) => {
                // setup-python reads the file only when `python-version` is empty.
                with.insert(
                    "python-version".to_string(),
                    Value::from(format!("${{{{ steps.compute_hash.outputs.{output} }}}}")),
                );
                with.insert(
                    "python-version-file".to_string(),
                    Value::from(format!(
                        "${{{{ steps.compute_hash.outputs.{output} == '' && '{}' || '' }}}}",
                        file.replace('\'', "''")
                    )),
                );
            }
            (None, Some(file)) => {
                with.insert("python-version-file".to_string(), Value::from(file.clone()));
            }
            (_, None) => {
                with.insert(
                    "python-version".to_string(),
                    Value::from(self.release("python_release", &self.version.spec)),
                );
            }
        }
        // Where setup-python gets a loose version as written, it takes any match in the runner's
        // tool cache, which gets new releases late: it must look for the newest.
        with.insert("check-latest".to_string(), Value::from(true));
        // A version with no stable release yet (`3.15`) resolves to its newest prerelease, and
        // setup-python installs one only when it's allowed to (#783).
        with.insert("allow-prereleases".to_string(), Value::from(true));
        with
    }

    /// The hash step's release for `prefix`, falling back to `spec`, or `spec` alone without a
    /// hash step.
    fn release(&self, prefix: &str, spec: &str) -> String {
        if self.hashed {
            format!(
                "${{{{ steps.compute_hash.outputs.{} || '{}' }}}}",
                release_output(prefix, &self.path),
                spec.replace('\'', "''")
            )
        } else {
            spec.to_string()
        }
    }

    /// The files the cache key covers, quoted for `hashFiles`.
    fn lock_files(&self) -> String {
        let files: Vec<String> = match self.manager {
            Manager::Uv => vec![crate::modules::in_path(&self.path, "uv.lock")],
            // Every file pip reads, the `-r` and `-c` files included.
            Manager::Pip => {
                let mut files = self.requirements.clone();
                files.extend(
                    self.also
                        .iter()
                        .map(|file| file.trim_start_matches('/').to_string()),
                );
                files.sort();
                files.dedup();
                files
            }
        };
        files
            .iter()
            .map(|file| format!("'{}'", file.replace('\'', "''")))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn install_command(&self) -> String {
        match self.manager {
            Manager::Uv => {
                let mut command = "uv sync --locked".to_string();
                if self.all_packages {
                    command.push_str(" --all-packages");
                }
                if self.all_extras {
                    command.push_str(" --all-extras");
                }
                for group in &self.groups {
                    command.push_str(&format!(" --group {group}"));
                }
                for extra in &self.extras {
                    command.push_str(&format!(" --extra {extra}"));
                }
                for group in &self.only_groups {
                    command.push_str(&format!(" --only-group {group}"));
                }
                command
            }
            Manager::Pip => {
                // Exactly the hashed set: pip would otherwise add each package's own dependencies at
                // whatever the index has that day, which no file pins. `pip check` fails the job
                // when the files aren't the complete set (`pip-compile` output).
                let mut command = "python -m pip install --no-deps".to_string();
                for file in &self.requirements {
                    let relative = match self.path.as_str() {
                        "." => file.as_str(),
                        path => file
                            .strip_prefix(&format!("{path}/"))
                            .unwrap_or(file.as_str()),
                    };
                    command.push_str(&format!(" -r {relative}"));
                }
                command.push_str(" && python -m pip check");
                command
            }
        }
    }

    fn in_dir(&self, command: &str) -> String {
        if self.path == "." {
            format!("{command}\n")
        } else {
            format!("cd {} && {command}\n", self.path)
        }
    }
}
