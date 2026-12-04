//! Replaying one commit: which workflows run, which jobs could skip at all, and each job's
//! outcome.

use super::model::{Outcome, PassStore};
use super::report::{CommitResult, HashError, JobTotals};
use super::triggers;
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
}

/// Replays `config` at one commit, checked out at `root`. `workflows` are the ones named with
/// `--workflow` (all of them, triggers permitting, when empty).
pub(super) fn replay_commit(
    config: &CigenConfig,
    root: &Path,
    commit: &super::history::Commit,
    workflows: &[String],
    branch: Option<&str>,
    state: &mut State,
) -> CommitResult {
    state.other_providers |= config.providers.iter().any(|p| p != "github");
    // File digests are cached by path, so each commit starts a fresh cache.
    let mut files = FileHasher::new(None);
    let mut result = CommitResult::new(commit);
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
        let totals = state.jobs.entry(id.clone()).or_default();
        let outcome = match skip_flow(config, id, "github") {
            Err(reason) => {
                totals.always_ran += 1;
                totals.always_runs_because.insert(reason.to_string());
                state.always_runs.insert(reason);
                Outcome::Ran
            }
            Ok(()) => match hash_job(config, id, root, &mut files, None, None) {
                Ok(hash) => state.store.run(id, &hash.hash, commit.time),
                // CI's hash step would fail too, and a failed run records no pass.
                Err(error) => {
                    let error = format!("{error:#}").replace(&format!("{}/", root.display()), "");
                    result.hash_errors.push(HashError {
                        job: id.clone(),
                        error,
                    });
                    Outcome::Ran
                }
            },
        };
        match outcome {
            Outcome::Ran => {
                totals.ran += 1;
                result.ran.push(id.clone());
            }
            Outcome::Skipped => {
                totals.skipped += 1;
                result.skipped.push(id.clone());
            }
        }
    }
    result
}
