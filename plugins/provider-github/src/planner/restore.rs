//! Carrying a producer's outputs to the jobs that need it, and restoring them when the plan skips
//! it (DIRECTION.md, "Restoring a skipped producer's outputs"). A planned job with `artifacts:`
//! that may record itself (`saves_own_record`) checks its outputs and packs them into one tar
//! before it says it passed, and uploads the tar as a run artifact, on every trigger. After it
//! passes, it saves the tar as its pass record: one Actions cache entry, under its pass key plus
//! `/<run id>-<attempt>`, since keys are immutable and a rerun must refresh it. The planner looks
//! the newest one up by the prefix `<pass key>/`, which no gate-recorded pass (the bare pass key,
//! saved before the job had `artifacts:`) can match, and outputs the exact key it matched.
//!
//! Each job that needs it and can take the outputs (`receives`) gets them after its checkout,
//! whose clean would delete them: the run's artifact when the producer ran, or the exact entry
//! the plan matched when the plan skipped it (only for a job in `restored`, whose edge lets the
//! producer skip). It unpacks them and checks every output before its own steps, failing with
//! the likely cause and the fix when one is missing: never a silent rebuild.
//!
//! An entry's version hashes its paths and the compression method, so the producer and each job
//! that restores it run where the planner does: on a Linux runner, not in a container (whose tar
//! may lack zstd). Anything else records through the gate, or keeps the producer running.

use super::{PASSED, PLAN_JOB, Planning, pass_key};
use cigen::github_events::recording_event;
use cigen::plugin::protocol::JobDefinition;
use cigen::schema::RunnerOs;
use serde_yaml::{Mapping, Value};

/// Whether `job` runs where the planner does: on a Linux runner, not in a container.
pub(super) fn caches_like_planner(job: &JobDefinition) -> bool {
    let container = cigen::planning::runs_in_container(job)
        || crate::runner::determine_runner(&job.image, &job.default_runs_on)
            .1
            .is_some();
    let platforms = cigen::planning::runner_platforms(job);
    !container
        && !platforms.is_empty()
        && platforms
            .iter()
            .all(|platform| platform.is_some_and(|platform| platform.os == RunnerOs::Linux))
}

/// The tar job `name`'s outputs are packed into, as the cache entry's one path.
pub(super) fn entry_path(name: &str) -> String {
    format!("~/.cache/cigen/outputs/{name}.tar")
}

/// The run artifact a producer uploads its tar as.
fn artifact_name(name: &str) -> String {
    format!("cigen-outputs-{name}")
}

/// Where a job downloads a producer's run artifact.
const DOWNLOADS: &str = "${{ runner.temp }}/cigen-outputs";

/// The id of a job's step that restores producer `name`'s entry.
fn restore_id(name: &str) -> String {
    format!("cigen_restore_{name}")
}

/// The prefix every entry of job `name` for the hash `hash` (a GitHub expression) starts with.
pub(super) fn entry_prefix(name: &str, hash: &str) -> String {
    format!("{}/", pass_key(name, hash))
}

impl<'a> Planning<'a> {
    /// Whether planned job `name` carries its outputs and saves them as its own pass record, in
    /// place of the gate's: it has `artifacts:`, the gate could record it with no condition on
    /// other jobs (`needs_passed`), and it runs where the planner does.
    pub(crate) fn saves_own_record(&self, name: &str) -> bool {
        self.planned.get(name).is_some_and(|job| {
            !job.artifacts.is_empty()
                && !cigen::planning::runs_github_matrix(job)
                && self.records(name)
                && self.needs_passed(name).is_none()
                && caches_like_planner(job)
        })
    }

    /// The producers among `job`'s needs whose outputs it takes: when it runs where the planner
    /// does and its own `if` doesn't decide for itself.
    pub(super) fn receives(&self, job: &JobDefinition) -> Vec<&'a JobDefinition> {
        let decides_itself = super::condition::configured_condition(job)
            .ok()
            .flatten()
            .is_some_and(|own| super::condition::decides_itself(&own));
        if decides_itself || job.extra.contains_key("uses") || !caches_like_planner(job) {
            return Vec::new();
        }
        job.needs
            .iter()
            .filter(|need| self.saves_own_record(need))
            .filter_map(|need| self.planned.get(need.as_str()).copied())
            .collect()
    }

    /// The producers `job` restores where the plan skips them: those it takes the outputs of
    /// and takes nothing else from (its `restores`).
    pub(crate) fn restored(&self, job: &JobDefinition) -> Vec<&'a JobDefinition> {
        self.receives(job)
            .into_iter()
            .filter(|producer| job.restores.contains(&producer.id))
            .collect()
    }

    /// A job's steps after its checkout, for each producer whose outputs it takes: the run's
    /// artifact when the producer ran, the exact entry the plan matched when it skipped, then
    /// the unpacking and check of every output.
    pub(crate) fn restore_steps(&self, job: &JobDefinition) -> Vec<Mapping> {
        let restored = self.restored(job);
        let mut steps = Vec::new();
        for producer in self.receives(job) {
            let name = &producer.id;
            let ran = format!("needs.{name}.result == 'success'");
            let skipped = format!("needs.{PLAN_JOB}.outputs.plan_{name} == 'skip'");
            let restores = restored.iter().any(|restored| restored.id == *name);
            // A self-hosted runner keeps its home: no tar from an earlier job may count.
            let mut env = Mapping::new();
            env.insert("CIGEN_PRODUCER".into(), Value::String(name.clone()));
            let mut clear = Mapping::new();
            clear.insert(
                "name".into(),
                Value::String(format!("Clear {name}'s outputs")),
            );
            clear.insert("env".into(), Value::Mapping(env));
            clear.insert("run".into(), super::restore_scripts::clear().into());
            clear.insert("shell".into(), "bash".into());
            steps.push(clear);

            let mut with = Mapping::new();
            with.insert("name".into(), Value::String(artifact_name(name)));
            with.insert("path".into(), DOWNLOADS.into());
            let mut download = Mapping::new();
            download.insert(
                "name".into(),
                Value::String(format!("Download {name}'s outputs")),
            );
            download.insert("if".into(), Value::String(ran.clone()));
            // A missing artifact fails at the unpacking, which says why and what to do.
            download.insert("continue-on-error".into(), Value::Bool(true));
            download.insert("uses".into(), cigen::actions::DOWNLOAD_ARTIFACT.into());
            download.insert("with".into(), Value::Mapping(with));
            steps.push(download);

            if restores {
                let mut with = Mapping::new();
                with.insert("path".into(), Value::String(entry_path(name)));
                with.insert(
                    "key".into(),
                    Value::String(format!(
                        "${{{{ needs.{PLAN_JOB}.outputs.matched_{name} }}}}"
                    )),
                );
                let mut restore = Mapping::new();
                restore.insert(
                    "name".into(),
                    Value::String(format!("Restore {name}'s outputs")),
                );
                restore.insert("id".into(), Value::String(restore_id(name)));
                restore.insert("if".into(), Value::String(skipped.clone()));
                restore.insert("uses".into(), cigen::actions::CACHE_RESTORE.into());
                restore.insert("with".into(), Value::Mapping(with));
                steps.push(restore);
            }

            let mut env = Mapping::new();
            let condition = |expression: &str| format!("${{{{ {expression} && 'true' || '' }}}}");
            for (variable, value) in [
                ("CIGEN_JOB", job.id.clone()),
                ("CIGEN_PRODUCER", name.clone()),
                ("CIGEN_OUTPUTS", producer.artifacts.join("\n")),
                ("CIGEN_SKIPPED", condition(&skipped)),
                (
                    "CIGEN_HASH",
                    format!("${{{{ needs.{PLAN_JOB}.outputs.hash_{name} }}}}"),
                ),
                (
                    "CIGEN_KEY",
                    format!("${{{{ needs.{PLAN_JOB}.outputs.matched_{name} }}}}"),
                ),
                // The key the restore found: a miss only warns, so the unpack checks it.
                (
                    "CIGEN_RESTORED",
                    if restores {
                        format!(
                            "${{{{ steps.{}.outputs.cache-matched-key }}}}",
                            restore_id(name)
                        )
                    } else {
                        String::new()
                    },
                ),
            ] {
                env.insert(variable.into(), Value::String(value));
            }
            let mut check = Mapping::new();
            check.insert(
                "name".into(),
                Value::String(format!("Unpack {name}'s outputs")),
            );
            check.insert(
                "if".into(),
                Value::String(if restores {
                    format!("{ran} || {skipped}")
                } else {
                    ran
                }),
            );
            check.insert("env".into(), Value::Mapping(env));
            check.insert(
                "run".into(),
                Value::String(super::restore_scripts::unpack().into()),
            );
            check.insert("shell".into(), "bash".into());
            steps.push(check);
        }
        steps
    }

    /// A producer's steps before it says it passed: the check that its steps made every output,
    /// so a pass is never recorded without them, the tar, and its upload for this run's jobs.
    pub(crate) fn pack_steps(&self, job: &JobDefinition) -> Vec<Mapping> {
        if !self.saves_own_record(&job.id) {
            return Vec::new();
        }
        let mut env = Mapping::new();
        env.insert("CIGEN_JOB".into(), Value::String(job.id.clone()));
        env.insert(
            "CIGEN_OUTPUTS".into(),
            Value::String(job.artifacts.join("\n")),
        );
        let mut pack = Mapping::new();
        pack.insert("name".into(), "Pack the job's outputs".into());
        pack.insert("env".into(), Value::Mapping(env));
        pack.insert(
            "run".into(),
            Value::String(super::restore_scripts::pack().into()),
        );
        pack.insert("shell".into(), "bash".into());

        let mut with = Mapping::new();
        with.insert("name".into(), Value::String(artifact_name(&job.id)));
        with.insert(
            "path".into(),
            Value::String(format!("{DOWNLOADS}/{}.tar", job.id)),
        );
        with.insert("if-no-files-found".into(), "error".into());
        with.insert("retention-days".into(), Value::Number(1.into()));
        let mut upload = Mapping::new();
        upload.insert("name".into(), "Upload the job's outputs".into());
        upload.insert("uses".into(), cigen::actions::UPLOAD_ARTIFACT.into());
        upload.insert("with".into(), Value::Mapping(with));
        vec![pack, upload]
    }

    /// A producer's last step, after it says it passed: the entry holding its outputs, which
    /// is its pass record, under the conditions the gate records a pass on.
    pub(crate) fn own_record_steps(&self, job: &JobDefinition) -> Vec<Mapping> {
        if !self.saves_own_record(&job.id) {
            return Vec::new();
        }
        let mut with = Mapping::new();
        with.insert("path".into(), Value::String(entry_path(&job.id)));
        with.insert(
            "key".into(),
            Value::String(format!(
                "{}${{{{ github.run_id }}}}-${{{{ github.run_attempt }}}}",
                entry_prefix(&job.id, "steps.compute_hash.outputs.job_hash")
            )),
        );
        let mut save = Mapping::new();
        save.insert("name".into(), "Save the job's pass and outputs".into());
        save.insert(
            "if".into(),
            Value::String(format!(
                "env.ACT != 'true' && steps.{PASSED}.outputs.{PASSED} == 'true' && {}",
                recording_event()
            )),
        );
        // A record that can't be saved costs a rerun later, never the job.
        save.insert("continue-on-error".into(), Value::Bool(true));
        save.insert("uses".into(), cigen::actions::CACHE_SAVE.into());
        save.insert("with".into(), Value::Mapping(with));
        vec![save]
    }
}

#[cfg(test)]
#[path = "restore_tests.rs"]
mod tests;
