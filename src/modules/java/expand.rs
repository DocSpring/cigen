//! The steps the java module adds on GitHub Actions.
//!
//! `actions/setup-java` installs the JDK at the release the hash step resolved a loose Temurin
//! version to (`java_release_<digest of path>`), else the version as written, never from a
//! version file, so the version the hash covers is the one installed. Its JDK cache is on, and
//! saves only where the module's caches do (`cache-read-only` elsewhere).
//!
//! Maven's local repository (`~/.m2/repository`) is cigen's own cache, not setup-java's: setup-java
//! saves on every ref and under every trigger, and it would save the project's own artifacts.
//! Its key names the OS, the architecture and the files setup-java v6.3.0 keys Maven on (every
//! `pom.xml`, the wrapper's settings and `.mvn/extensions.xml`), plus parent poms and
//! `.mvn/extensions.xml` above `path`. It falls back to the newest cache for the same OS and
//! architecture. The project's own artifacts are removed right after the restore and again before
//! the save: a restored SNAPSHOT of a sibling module would otherwise stand in for the code the
//! commit builds. Every SNAPSHOT and Maven's download markers go too (`super::REMOVE_SNAPSHOTS`). The save comes after the job's own steps,
//! since Maven downloads while they run, and only on `save_branch` under a trigger that runs its
//! own ref's code (`modules::save_branch`). The wrapper's Maven (`~/.m2/wrapper/dists`) has a cache
//! of its own, keyed by the wrapper's settings alone, as setup-java's is.
//!
//! The save condition is written once per job: the first step the module adds (`java_save`)
//! outputs `save=true` where the job saves, and every save step and setup-java's
//! `cache-read-only` read that output. A step output, never an environment variable: a step's
//! code can set the job's environment for the steps after it (`$GITHUB_ENV`), but no step can
//! change another's outputs. Each save takes its key from its restore (`cache-primary-key`).
use super::Java;
use super::action_steps::with_form;
use super::version::Java as Version;
use crate::hashing::floating::release_output;
use crate::modules::Expansion;
use crate::modules::in_path;
use crate::modules::steps::{
    CACHE_RESTORE, CACHE_SAVE, cache_with, run, step_id, uses, with_condition, with_id,
};
use crate::schema::Step;
use serde_yaml::Value;
use std::collections::BTreeMap;

/// `actions/setup-java` v6.3.0.
pub const SETUP_JAVA: &str = crate::actions::SETUP_JAVA;

pub(super) const REPOSITORY: &str = "~/.m2/repository";
pub(super) const DISTS: &str = "~/.m2/wrapper/dists";

/// `step`, a clean-up whose list grows with the project's poms, marked for the GitHub provider
/// to run from one shared script (`cigen::generated::SHARED_STEP_KEY`) where the job can.
fn shared(mut step: Step) -> Step {
    if let Step::Run(run) = &mut step {
        run.extra.insert(
            crate::generated::SHARED_STEP_KEY.to_string(),
            Value::from("java-clean"),
        );
    }
    step
}

/// The step that outputs `save=true` where the job saves the module's caches.
fn save_step(id: &str, condition: &str) -> Step {
    with_id(
        with_condition(
            run(
                "Check whether this run saves Java's caches",
                "echo save=true >> \"$GITHUB_OUTPUT\"\n",
            ),
            condition,
        ),
        id,
    )
}

impl Java {
    /// The id of the step that says whether the job saves.
    fn save_id(&self) -> String {
        step_id("java_save", &self.path)
    }

    /// True where the job saves, as an operand of `&&`.
    fn saves(&self) -> String {
        format!("steps.{}.outputs.save == 'true'", self.save_id())
    }

    pub(super) fn github(&self) -> Expansion {
        let mut before = Vec::new();
        if self.cache {
            before.push(save_step(
                &self.save_id(),
                &self.save_branch.github_condition(),
            ));
        }
        before.push(uses("Set up Java", SETUP_JAVA, self.setup_java()));
        let mut after = Vec::new();
        if !self.cache {
            return Expansion {
                before,
                ..Default::default()
            };
        }
        let restore = step_id("maven_cache", &self.path);
        let prefix = "java-maven-v1-${{ runner.os }}-${{ runner.arch }}-".to_string();
        let key = format!("{prefix}${{{{ hashFiles({}) }}}}", self.key_files());
        before.push(with_id(
            uses(
                "Restore Maven's repository",
                CACHE_RESTORE,
                cache_with(REPOSITORY, key, Some(prefix)),
            ),
            &restore,
        ));
        before.push(shared(run(
            "Remove the project's artifacts and SNAPSHOTs from Maven's repository",
            self.clean(),
        )));
        let save = format!(
            "{} && steps.{restore}.outputs.cache-hit != 'true'",
            self.saves()
        );
        after.push(with_condition(
            shared(run(
                "Remove the project's artifacts and SNAPSHOTs before saving",
                self.clean(),
            )),
            &save,
        ));
        after.push(with_condition(
            uses(
                "Save Maven's repository",
                CACHE_SAVE,
                cache_with(REPOSITORY, primary_key(&restore), None),
            ),
            &save,
        ));
        if self.wrapper {
            let wrapper = step_id("maven_wrapper", &self.path);
            let key = format!(
                "java-maven-wrapper-v1-${{{{ runner.os }}}}-${{{{ runner.arch }}}}-${{{{ hashFiles('{}') }}}}",
                in_path(&self.path, super::WRAPPER)
            );
            before.push(with_id(
                uses(
                    "Restore the Maven wrapper",
                    CACHE_RESTORE,
                    cache_with(DISTS, key, None),
                ),
                &wrapper,
            ));
            after.push(with_condition(
                uses(
                    "Save the Maven wrapper",
                    CACHE_SAVE,
                    cache_with(DISTS, primary_key(&wrapper), None),
                ),
                &format!(
                    "{} && steps.{wrapper}.outputs.cache-hit != 'true'",
                    self.saves()
                ),
            ));
        }
        // The same steps again as two local actions (`super::actions`), for a job that reads the
        // shared files; the GitHub provider keeps one form or the other.
        let form = |steps: Vec<Step>, value: &str| -> Vec<Step> {
            steps
                .into_iter()
                .map(|step| with_form(step, value))
                .collect()
        };
        let shared = crate::generated::shared_form(&super::actions::digest());
        let mut before = form(before, crate::generated::INLINE_FORM);
        let mut after = form(after, crate::generated::INLINE_FORM);
        let id = self.actions_id();
        before.push(with_form(with_id(self.restore_action(), &id), &shared));
        after.push(with_form(self.save_action(&id), &shared));
        Expansion {
            before,
            after,
            ..Default::default()
        }
    }

    /// setup-java's inputs.
    pub(super) fn setup_java(&self) -> BTreeMap<String, Value> {
        let Version {
            spec, distribution, ..
        } = &self.version;
        let mut with = BTreeMap::new();
        with.insert(
            "distribution".to_string(),
            Value::from(distribution.clone()),
        );
        let version = if self.hashed && self.version.floats() {
            format!(
                "${{{{ steps.compute_hash.outputs.{} || '{spec}' }}}}",
                release_output("java_release", &self.path)
            )
        } else {
            spec.clone()
        };
        with.insert("java-version".to_string(), Value::from(version));
        if self.version.floats() {
            // A loose version handed over as written takes any match in the runner's tool cache,
            // which gets new releases late: it must look for the newest.
            with.insert("check-latest".to_string(), Value::from(true));
        }
        if self.cache {
            with.insert("cache-jdk".to_string(), Value::from(true));
            with.insert(
                "cache-read-only".to_string(),
                Value::from(format!(
                    "${{{{ steps.{}.outputs.save != 'true' }}}}",
                    self.save_id()
                )),
            );
        }
        with
    }

    /// The files the repository's key covers, quoted for `hashFiles`.
    pub(super) fn key_files(&self) -> String {
        super::KEY_FILES
            .iter()
            .map(|file| in_path(&self.path, file))
            .chain(self.key_files_above())
            .map(|file| format!("'{file}'"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// The key the restore step `id` looked up first, which its save saves under.
fn primary_key(id: &str) -> String {
    format!("${{{{ steps.{id}.outputs.cache-primary-key }}}}")
}
