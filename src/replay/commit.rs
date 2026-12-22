//! Replaying one commit: which workflows run, which jobs could skip at all, and each job's
//! outcome.

use super::hasher::{Generated, Hasher, Hashes};
use super::model::{Outcome, PassStore};
use super::report::{CommitResult, HashError, JobTotals};
use super::{planner, runs, triggers};
use crate::schema::CigenConfig;
use crate::skip_flow::{AlwaysRuns, SkipFlows};
use std::collections::{BTreeMap, BTreeSet};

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
    /// Jobs that run in or beside an image by tag (`rust:latest`), or use an action by tag or
    /// branch (`actions/setup-node@v4`), with the tags
    pub image_jobs: BTreeMap<String, BTreeSet<String>>,
    /// A job with an image tag runs on every commit: replay can't know a tag's past digests.
    /// `false` with `--assume-fixed-images` or `--no-resolve`.
    pub image_tags_run: bool,
    /// Some run couldn't run the `cigen_install` job's build (another platform)
    pub no_cigen: bool,
    /// The cigen release replay models, when some Windows run couldn't install it (it has no
    /// Windows build)
    pub no_windows_release: Option<String>,
    /// Why replay couldn't read a `skip: planner` workflow as the planner would, the first time
    pub planner_unread: Option<String>,
}

/// One run of a job at the commit, before the planner's rule is applied.
pub(super) struct Pending {
    pub name: String,
    pub entries: runs::Entries,
    /// The run's outcome, or why it always runs
    pub outcome: Result<Outcome, String>,
    /// It runs in an image by tag, and `--assume-fixed-images` isn't on: every entry always runs
    pub image_tags: bool,
    /// Whether it counts. A job replay leaves out for its `if:` doesn't, but the planner still
    /// plans it, so it can make the jobs it needs run.
    pub counted: bool,
    /// The hash it looked its pass up with, which it records when it runs and may record
    pub hash: Option<String>,
}

const UNRESOLVED: &str =
    "cigen can't resolve its runner (an expression), so replay can't tell whether it could skip";
const NO_CIGEN: &str = "its runner can't run the cigen the `cigen_install` job builds";
const IMAGE_TAGS: &str = "it runs in an image by tag, or uses an action by tag or branch, whose \
                          digest or commit at a past commit replay can't know \
                          (`--assume-fixed-images` for the upper bound)";

impl State {
    /// A replay's state before its first commit.
    pub fn new(expiry_days: Option<u64>, image_tags_run: bool) -> Self {
        Self {
            store: PassStore::new(expiry_days),
            jobs: BTreeMap::new(),
            seen_workflows: BTreeSet::new(),
            left_out: BTreeMap::new(),
            always_runs: BTreeSet::new(),
            other_providers: false,
            left_out_jobs: BTreeMap::new(),
            unlisted_matrix: BTreeSet::new(),
            image_jobs: BTreeMap::new(),
            image_tags_run,
            no_cigen: false,
            no_windows_release: None,
            planner_unread: None,
        }
    }
}

/// The hashes of every run [`replay_commit`] looks a pass up for, with `config` checked out at
/// `root`: the first pass (#885). Its state is thrown away: only the hashes count.
pub(super) fn hash_commit(
    config: &CigenConfig,
    root: &std::path::Path,
    commit: &super::history::Commit,
    workflows: &[String],
    branch: Option<&str>,
    hashable: bool,
) -> Hashes {
    let mut hasher = Hasher::live(root);
    let mut scratch = State::new(None, false);
    runs(
        config,
        commit,
        workflows,
        branch,
        hashable,
        &mut scratch,
        &mut hasher,
    );
    hasher.into_hashes()
}

/// Replays `config` at one commit, with the hashes the first pass kept and the GitHub jobs the
/// config generates there. `workflows` are the ones named with `--workflow` (all of them,
/// triggers permitting, when empty). When `hashable` is false (the config's modules don't fit
/// the commit), every job runs: CI's hash step would fail.
#[allow(clippy::too_many_arguments)]
pub(super) fn replay_commit(
    config: &CigenConfig,
    commit: &super::history::Commit,
    workflows: &[String],
    branch: Option<&str>,
    hashable: bool,
    state: &mut State,
    hashes: &Hashes,
    generated: &Generated,
) -> CommitResult {
    let mut hasher = Hasher::Kept(hashes);
    let (mut result, mut pending) = runs(
        config,
        commit,
        workflows,
        branch,
        hashable,
        state,
        &mut hasher,
    );
    let version = runs::modeled_version();
    let source = runs::CigenSource::of(config, &version);
    decide(
        config,
        commit,
        state,
        generated,
        &mut result,
        &mut pending,
        source,
        &version,
    );
    result
}

/// Each run of `config`'s jobs at `commit`, its pass looked up with its hash from `hasher`.
fn runs(
    config: &CigenConfig,
    commit: &super::history::Commit,
    workflows: &[String],
    branch: Option<&str>,
    hashable: bool,
    state: &mut State,
    hasher: &mut Hasher,
) -> (CommitResult, Vec<Pending>) {
    state.other_providers |= config.providers.iter().any(|p| p != "github");
    let mut result = CommitResult::new(commit);
    let left_out = super::left_out::left_out(config, branch);
    let version = runs::modeled_version();
    let source = runs::CigenSource::of(config, &version);
    let mut pending = Vec::new();
    let skip_flows = SkipFlows::new(config);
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
        if let Some(reason) = left_out.jobs.get(id) {
            state
                .left_out_jobs
                .entry(id.clone())
                .or_insert_with(|| reason.clone());
            let instances = runs::instances(config, id)
                .unwrap_or_else(|_| vec![runs::Instance::whole(id, job)]);
            for instance in instances {
                pending.push(never_runs(config, instance, source));
            }
            continue;
        }
        let eligible = skip_flows.of(id, "github");
        // A cigen `matrix:` job is one job per instance, each hashed with its entry, as CI does.
        let instances = runs::instances(config, id).unwrap_or_else(|error| {
            result.hash_errors.push(HashError {
                job: id.clone(),
                error: format!("its matrix doesn't expand: {error:#}"),
            });
            vec![runs::Instance::whole(id, job)]
        });
        for instance in instances {
            if let Some(reason) = left_out.instances.get(&instance.name) {
                state
                    .left_out_jobs
                    .entry(instance.name.clone())
                    .or_insert_with(|| reason.clone());
                pending.push(never_runs(config, instance, source));
                continue;
            }
            // Each instance of a `matrix:` job gets its own skip flow, as generated: one that
            // can't place a directory doesn't keep the others from skipping.
            let eligible = match &instance.entry {
                Some(_) => skip_flows.of_instance(id, &instance.name, "github"),
                None => eligible,
            };
            let name = instance.name;
            let entries = runs::entries(config, &instance.job, source);
            let mut image_tags = false;
            let mut hashed = None;
            let outcome = match eligible {
                Err(reason) => {
                    state.always_runs.insert(reason);
                    Err(reason.to_string())
                }
                Ok(()) if !hashable => Ok(Outcome::Ran),
                Ok(()) => match hasher.hash(config, id, instance.entry.as_deref(), &name) {
                    Ok(hash) => {
                        if !hash.tags.is_empty() {
                            image_tags = state.image_tags_run;
                            state
                                .image_jobs
                                .entry(name.clone())
                                .or_default()
                                .extend(hash.tags);
                        }
                        hashed = Some(hash.hash.clone());
                        match hash.used_once {
                            // A value used once matches no pass, at this commit or any
                            // other: the job always runs, as `explain` says. Image tags
                            // say so with their own reason, but only where replay counts
                            // them as running (not under `--assume-fixed-images` or
                            // `--no-resolve`).
                            Some(reason) if !image_tags => Err(reason),
                            _ => Ok(state.store.lookup(&name, &hash.hash, commit.time)),
                        }
                    }
                    // CI's hash step would fail too, and a failed run records no pass.
                    Err(error) => {
                        result.hash_errors.push(HashError {
                            job: name.clone(),
                            error,
                        });
                        Ok(Outcome::Ran)
                    }
                },
            };
            pending.push(Pending {
                name,
                entries,
                outcome,
                image_tags,
                counted: true,
                hash: hashed,
            });
        }
    }
    (result, pending)
}

/// Applies the planner's rule to a commit's runs, records their passes and counts them.
#[allow(clippy::too_many_arguments)]
fn decide(
    config: &CigenConfig,
    commit: &super::history::Commit,
    state: &mut State,
    generated: &Generated,
    result: &mut CommitResult,
    pending: &mut Vec<Pending>,
    source: runs::CigenSource,
    version: &str,
) {
    let mut closure = planner::Closure::default();
    if let Err(error) = planner::run_needs(config, generated, pending, &mut closure) {
        // Replay must never count a skip CI wouldn't make: without the planner's view, every run
        // at this commit counts as ran.
        for run in pending.iter_mut() {
            if let Ok(Outcome::Skipped) = run.outcome {
                run.outcome = Ok(Outcome::Ran);
            }
        }
        state.planner_unread.get_or_insert(error);
    }
    super::records::record(config, generated, pending, &mut state.store, commit.time);
    for Pending {
        name,
        entries,
        outcome,
        image_tags,
        counted,
        hash,
    } in std::mem::take(pending)
    {
        if !counted {
            continue;
        }
        if let Some(hash) = hash {
            result.hashes.insert(name.clone(), hash);
        }
        if !entries.listed {
            state.unlisted_matrix.insert(name.clone());
        }
        let totals = state.jobs.entry(name.clone()).or_default();
        if let Some(dependents) = closure.ran_for.get(&name) {
            totals.ran_for.extend(dependents.iter().cloned());
        }
        if let Some(dependents) = closure.skipped_while.get(&name) {
            totals.skipped_while.extend(dependents.iter().cloned());
        }
        if let Some(dependents) = closure.restored_while.get(&name) {
            totals.restored_while.extend(dependents.iter().cloned());
        }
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
                // A run that can't run the install job's cigen build, or whose runner cigen
                // can't resolve, can't skip.
                let cant = entries.no_cigen + entries.unresolved;
                totals.ran += cant;
                totals.skipped += entries.count - cant;
                result.skipped.push(name);
            }
        }
        // Every entry already counts as always running for its image tags.
        if image_tags {
            totals.always_ran += entries.count;
            totals.always_runs_because.insert(IMAGE_TAGS.to_string());
        } else if entries.unresolved > 0 && can_skip {
            totals.always_ran += entries.unresolved;
            totals.always_runs_because.insert(UNRESOLVED.to_string());
        }
        if !image_tags && entries.no_cigen > 0 && can_skip {
            totals.always_ran += entries.no_cigen;
            let reason = match source {
                runs::CigenSource::Job(_) => {
                    state.no_cigen = true;
                    NO_CIGEN.to_string()
                }
                runs::CigenSource::Release { .. } => {
                    state.no_windows_release = Some(version.to_string());
                    format!("cigen {version} has no Windows release to install")
                }
            };
            totals.always_runs_because.insert(reason);
        }
    }
}

/// A run of a job left out for its `if:` ([`super::left_out`]): it isn't counted, and it never
/// runs on a push, so it never records a pass; the planner runs it (GitHub then skips it for its
/// `if:`), and so the jobs it needs, every time.
fn never_runs(
    config: &CigenConfig,
    instance: runs::Instance,
    source: runs::CigenSource,
) -> Pending {
    Pending {
        entries: runs::entries(config, &instance.job, source),
        name: instance.name,
        outcome: Ok(Outcome::Ran),
        image_tags: false,
        counted: false,
        hash: None,
    }
}
