//! Replaying one commit: which workflows run, which jobs could skip at all, and each job's
//! outcome.

use super::model::{Outcome, PassStore};
use super::report::{CommitResult, HashError, JobTotals};
use super::{runs, triggers};
use crate::hashing::{FileHasher, hash_job};
use crate::schema::CigenConfig;
use crate::skip_flow::{AlwaysRuns, skip_flow};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// What the replay accumulates across commits.
pub(super) struct State {
    pub store: PassStore,
    pub jobs: BTreeMap<String, JobTotals>,
    pub seen_workflows: BTreeSet<String>,
    /// Workflows left out because GitHub's trigger filters would hold them back, with why
    pub left_out: BTreeMap<String, String>,
    /// Why jobs ran without a chance to skip, across the replay
    pub always_runs: BTreeSet<AlwaysRuns>,
    /// Some commit's config also generates for a provider other than GitHub
    pub other_providers: bool,
    /// Jobs left out because they may not run on a push (an `if:`, or needing such a job)
    pub left_out_jobs: BTreeMap<String, String>,
    /// GitHub `strategy.matrix` jobs whose entries come from an expression, counted as one run
    pub unlisted_matrix: BTreeSet<String>,
    /// Some run couldn't run the `cigen_install` job's build (another platform)
    pub no_cigen: bool,
    /// The cigen release replay models, when some Windows run couldn't install it (it has no
    /// Windows build)
    pub no_windows_release: Option<String>,
}

const NO_CIGEN: &str = "its runner can't run the cigen the `cigen_install` job builds";

/// Replays `config` at one commit, checked out at `root`. `workflows` are the ones named with
/// `--workflow` (all of them, triggers permitting, when empty). When `hashable` is false (the
/// config's modules don't fit the commit), every job runs: CI's hash step would fail.
pub(super) fn replay_commit(
    config: &CigenConfig,
    root: &Path,
    commit: &super::history::Commit,
    workflows: &[String],
    branch: Option<&str>,
    hashable: bool,
    state: &mut State,
) -> CommitResult {
    state.other_providers |= config.providers.iter().any(|p| p != "github");
    // File digests are cached by path, so each commit starts a fresh cache.
    let mut files = FileHasher::new(None);
    let mut result = CommitResult::new(commit);
    let left_out_jobs = runs::left_out_jobs(config);
    let version = runs::modeled_version();
    let source = runs::CigenSource::of(config, &version);
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or("ci");
        state.seen_workflows.insert(workflow.to_string());
        if !workflows.is_empty() {
            if !workflows.iter().any(|w| w == workflow) {
                continue;
            }
        } else if let Some(reason) = triggers::left_out(config, workflow, branch) {
            state.left_out.entry(workflow.to_string()).or_insert(reason);
            continue;
        }
        if let Some(reason) = left_out_jobs.get(id) {
            state
                .left_out_jobs
                .entry(id.clone())
                .or_insert_with(|| reason.clone());
            continue;
        }
        let eligible = skip_flow(config, id, "github");
        // A cigen `matrix:` job is one job per instance, each hashed with its entry, as CI does.
        let instances = runs::instances(config, id).unwrap_or_else(|error| {
            result.hash_errors.push(HashError {
                job: id.clone(),
                error: format!("its matrix doesn't expand: {error:#}"),
            });
            vec![runs::Instance::whole(id, job)]
        });
        for instance in instances {
            let name = instance.name;
            let entries = runs::entries(&instance.job, source);
            let outcome = match eligible {
                Err(reason) => {
                    state.always_runs.insert(reason);
                    Err(reason.to_string())
                }
                Ok(()) if !hashable => Ok(Outcome::Ran),
                Ok(()) => match hash_job(
                    config,
                    id,
                    root,
                    &mut files,
                    None,
                    instance.entry.as_deref(),
                    &crate::hashing::PipelineValues::default(),
                ) {
                    Ok(hash) => Ok(state.store.run(&name, &hash.hash, commit.time)),
                    // CI's hash step would fail too, and a failed run records no pass.
                    Err(error) => {
                        let error =
                            format!("{error:#}").replace(&format!("{}/", root.display()), "");
                        result.hash_errors.push(HashError {
                            job: name.clone(),
                            error,
                        });
                        Ok(Outcome::Ran)
                    }
                },
            };
            if !entries.listed {
                state.unlisted_matrix.insert(name.clone());
            }
            let totals = state.jobs.entry(name.clone()).or_default();
            totals.entries = (entries.count != 1 || !entries.listed).then_some(entries.count);
            let can_skip = outcome.is_ok();
            match outcome {
                Err(reason) => {
                    totals.ran += entries.count;
                    totals.always_ran += entries.count;
                    totals.always_runs_because.insert(reason);
                    result.ran.push(name);
                }
                Ok(Outcome::Ran) => {
                    totals.ran += entries.count;
                    result.ran.push(name);
                }
                Ok(Outcome::Skipped) => {
                    // A run that can't run the install job's cigen build can't skip.
                    totals.ran += entries.no_cigen;
                    totals.skipped += entries.count - entries.no_cigen;
                    result.skipped.push(name);
                }
            }
            if entries.no_cigen > 0 && can_skip {
                totals.always_ran += entries.no_cigen;
                let reason = match source {
                    runs::CigenSource::Job(_) => {
                        state.no_cigen = true;
                        NO_CIGEN.to_string()
                    }
                    runs::CigenSource::Release { .. } => {
                        state.no_windows_release = Some(version.clone());
                        format!("cigen {version} has no Windows release to install")
                    }
                };
                totals.always_runs_because.insert(reason);
            }
        }
    }
    result
}
