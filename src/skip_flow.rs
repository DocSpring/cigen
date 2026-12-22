//! Which jobs get a skip flow: the generated steps that hash a job's inputs and skip it when
//! that hash already passed. The core decides, once, and tells the provider
//! (`JobDefinition.skip_flow`); `cigen replay` asks the same question, so its estimate counts a
//! skip only where generated CI could make one.

use crate::checkout_options::TreeChange;
use crate::schema::{CigenConfig, Job};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

mod circleci_windows;
mod no_inputs;
pub mod without_inputs;
pub use circleci_windows::{circleci_windows_jobs, on_circleci_windows, warn_circleci_windows};
pub use no_inputs::{no_inputs_needs, warn_no_inputs_needs};

/// On CircleCI, a job with `parallelism` records its pass through a recorder job named with this
/// prefix and its id (`cigen_record_<job>`). The provider writes recorders, and
/// `cigen plan --circleci-continue` leaves one out with its job.
pub const CIRCLECI_RECORDER_PREFIX: &str = "cigen_record_";
/// The variable in a recorder's `environment` naming the job whose pass it records.
pub const CIRCLECI_RECORDS_VAR: &str = "CIGEN_RECORDS";

/// Why a job has no skip flow, so it runs on every commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AlwaysRuns {
    /// Only the GitHub and CircleCI providers generate a skip flow.
    UnsupportedProvider,
    /// The `cigen_install` job builds the cigen every other job uses, so it can't use it first.
    InstallBuilder,
    /// A job with no `inputs` has nothing to hash.
    NoInputs,
    /// A step uses a directory cigen can't place (a variable, an expression, a glob or a path
    /// outside the project), so it can't tell which files the step uses.
    UnplacedDirectory,
    /// A job it needs, directly or further up, always runs (it has no `inputs`, or calls a
    /// reusable workflow), and what that job makes can change on any commit.
    NeedAlwaysRuns,
    /// Its `checkout:` options keep its hash from reading this commit's files
    /// (`cigen::checkout_options`): a change could skip on an old pass.
    CheckoutElsewhere(TreeChange),
    /// A GitHub job that calls a reusable workflow runs no steps of its own, and cigen doesn't
    /// hash the workflow it calls.
    ReusableCaller,
    /// The job sets `always_run: true`. It still has a hash, so the jobs that need it keep
    /// their skip flows.
    Configured,
    /// A CircleCI job on a Windows executor: CircleCI hashes it on Linux, where the checkout has
    /// LF text, while it checks out CRLF (#300).
    CircleciWindows,
}

impl fmt::Display for AlwaysRuns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnsupportedProvider => "only GitHub and CircleCI skip jobs",
            Self::InstallBuilder => "it's the `cigen_install` job, which builds cigen",
            Self::NoInputs => "it has no `inputs`",
            Self::UnplacedDirectory => {
                "a step uses a directory cigen can't place (a variable, an expression, a glob, a path outside the project, or a change of directory it doesn't follow)"
            }
            Self::NeedAlwaysRuns => "a job it needs always runs",
            Self::CheckoutElsewhere(change) => return change.fmt(f),
            Self::ReusableCaller => "it calls a reusable workflow, which cigen doesn't hash",
            Self::Configured => "it sets `always_run`",
            Self::CircleciWindows => {
                "it runs on a CircleCI Windows executor, whose CRLF checkout CircleCI's Linux setup job can't hash"
            }
        })
    }
}

/// Whether `job_id` gets a skip flow when generated for `provider`. The job is looked up in
/// `config`, either as written (a `matrix:` job) or as the core expands it for a provider (one
/// job per matrix instance, whose hash step passes its entry to `cigen hash --matrix`). To ask
/// about many jobs of one config, build [`SkipFlows`] once.
pub fn skip_flow(config: &CigenConfig, job_id: &str, provider: &str) -> Result<(), AlwaysRuns> {
    SkipFlows::new(config).of(job_id, provider)
}

/// The skip flows of one config's jobs, reading each job's needs as generated, the jobs its stage
/// brings in included ([`crate::orchestrator::generated_needs`]), worked out once.
pub struct SkipFlows<'a> {
    config: &'a CigenConfig,
    needs: BTreeMap<String, BTreeSet<String>>,
    /// Each job's instances that name a directory cigen can't place, walked once: a job's skip
    /// flow reads every need's, so asking about every job walks each need many times (#950).
    /// `None` when its steps can't be read. Inside a snapshot, shared with every `SkipFlows` of
    /// an equal config ([`shared_walks`]).
    unplaced: Walks,
}

type UnplacedInstances = BTreeMap<String, BTreeSet<String>>;
type Walks = std::rc::Rc<std::cell::RefCell<BTreeMap<String, Option<UnplacedInstances>>>>;

/// How many configs' walks a snapshot holds: generating builds a `SkipFlows` for each check,
/// mostly of one or two configs (as loaded, and as expanded for a provider).
const SHARED_CONFIGS: usize = 4;

/// The walks of `config`'s jobs that every `SkipFlows` of an equal config shares, inside a
/// [`crate::pathspec::Snapshot`] (the files can't change): a fresh set outside one.
fn shared_walks(config: &CigenConfig) -> Walks {
    type Memo = Vec<(CigenConfig, Walks)>;
    crate::pathspec::snapshot_memo("skip_flow::walks", |memo: &mut Memo| {
        if let Some((_, walks)) = memo.iter().find(|(known, _)| known == config) {
            return walks.clone();
        }
        if memo.len() == SHARED_CONFIGS {
            memo.remove(0);
        }
        let walks = Walks::default();
        memo.push((config.clone(), walks.clone()));
        walks
    })
    .unwrap_or_default()
}

impl<'a> SkipFlows<'a> {
    /// A config the core expanded for a provider (`orchestrator::expand_instances`, which sets
    /// each job's `config_id`) already names its needs as generated, so they're read as they are.
    /// A config whose job graph doesn't build (generating it fails, with that error) falls back
    /// to the needs as written too.
    pub fn new(config: &'a CigenConfig) -> Self {
        let expanded = config.jobs.values().any(|job| job.config_id.is_some());
        let generated = (!expanded)
            .then(|| crate::orchestrator::generated_needs(config).ok())
            .flatten();
        let needs = generated.unwrap_or_else(|| {
            config
                .jobs
                .iter()
                .map(|(id, job)| (id.clone(), job.needs.iter().cloned().collect()))
                .collect()
        });
        Self {
            config,
            needs,
            unplaced: shared_walks(config),
        }
    }

    /// `inputs::unplaced_instances` of `job_id`, walked the first time it's asked for.
    fn unplaced(&self, job_id: &str) -> Option<UnplacedInstances> {
        if let Some(known) = self.unplaced.borrow().get(job_id) {
            return known.clone();
        }
        let found = crate::inputs::unplaced_instances(self.config, job_id).ok();
        (self.unplaced.borrow_mut()).insert(job_id.to_string(), found.clone());
        found
    }

    /// The jobs `job_id` needs as generated (its stage's included).
    pub(crate) fn needs_of(&self, job_id: &str) -> impl Iterator<Item = &String> {
        self.needs.get(job_id).into_iter().flatten()
    }

    /// Whether `job_id` needs `need`, directly or through other jobs, as generated.
    pub(crate) fn waits_for(&self, job_id: &str, need: &str) -> bool {
        let mut seen = BTreeSet::new();
        let mut queue = vec![job_id];
        while let Some(id) = queue.pop() {
            for next in self.needs_of(id) {
                if next == need {
                    return true;
                }
                if seen.insert(next.as_str()) {
                    queue.push(next);
                }
            }
        }
        false
    }

    /// Whether `job_id` gets a skip flow when generated for `provider`. A `matrix:` job gets
    /// one only if each of its instances does.
    pub fn of(&self, job_id: &str, provider: &str) -> Result<(), AlwaysRuns> {
        self.own(job_id, None, provider, &mut BTreeSet::new())
    }

    /// Whether `instance`, one of the jobs `matrix:` job `job_id` is generated as, gets a skip
    /// flow: as [`Self::of`], but only that instance's own steps count, as when it's generated.
    pub fn of_instance(
        &self,
        job_id: &str,
        instance: &str,
        provider: &str,
    ) -> Result<(), AlwaysRuns> {
        self.own(job_id, Some(instance), provider, &mut BTreeSet::new())
    }

    /// `of`, with `seen` the jobs already checked on the way here (the loader rejects cycles in
    /// `needs`; this keeps a bug there from recursing forever).
    fn own(
        &self,
        job_id: &str,
        instance: Option<&str>,
        provider: &str,
        seen: &mut BTreeSet<String>,
    ) -> Result<(), AlwaysRuns> {
        if provider != "github" && provider != "circleci" {
            return Err(AlwaysRuns::UnsupportedProvider);
        }
        let config = self.config;
        let job = config.jobs.get(job_id);
        // `cigen_install` names a config id (`tools/build`), and an expanded job is keyed by the
        // name it's generated as (`build`).
        let config_id = job.and_then(|job| job.config_id.as_deref());
        if config.cigen_install.job() == Some(config_id.unwrap_or(job_id)) {
            return Err(AlwaysRuns::InstallBuilder);
        }
        let Some(job) = job else {
            return Err(AlwaysRuns::NoInputs);
        };
        if provider == "github" && crate::schema::is_reusable_caller(job) {
            return Err(AlwaysRuns::ReusableCaller);
        }
        if job.inputs.is_empty() {
            return Err(AlwaysRuns::NoInputs);
        }
        if provider == "circleci" && on_circleci_windows(config, job) {
            return Err(AlwaysRuns::CircleciWindows);
        }
        // Skipping on what cigen could follow, when a step may run files it couldn't, risks a
        // false skip.
        let unplaced = self.unplaced(job_id);
        let placed = unplaced.is_some_and(|unplaced| match instance {
            Some(instance) => !unplaced.contains_key(instance),
            None => unplaced.is_empty(),
        });
        if !placed {
            return Err(AlwaysRuns::UnplacedDirectory);
        }
        if let Some(change) = crate::checkout_options::job_tree_change(job) {
            return Err(AlwaysRuns::CheckoutElsewhere(change));
        }
        if !seen.insert(job_id.to_string()) {
            return Ok(());
        }
        self.needs_skip(job_id, provider, seen)?;
        if job.always_run {
            return Err(AlwaysRuns::Configured);
        }
        Ok(())
    }

    /// Whether every job `job_id` needs can skip, as a job can only skip when each of them can:
    /// it uses what they made. The `cigen_install` job always runs, but every job in job mode
    /// needs it for cigen itself, so it doesn't count (it answers `InstallBuilder`). Nor does a
    /// job with `always_run` (`Configured`) whose own hash could skip: what it makes depends only
    /// on that hash. A CircleCI
    /// approval job (`type: approval`) has no steps and hands nothing on, so the walk goes
    /// through it to its own needs.
    fn needs_skip(
        &self,
        job_id: &str,
        provider: &str,
        seen: &mut BTreeSet<String>,
    ) -> Result<(), AlwaysRuns> {
        for need in self.needs.get(job_id).into_iter().flatten() {
            let result = match self.config.jobs.get(need) {
                Some(approval) if is_approval(approval) => {
                    if seen.insert(need.clone()) {
                        self.needs_skip(need, provider, seen)
                    } else {
                        Ok(())
                    }
                }
                _ => self.own(need, None, provider, seen),
            };
            match result {
                Ok(()) | Err(AlwaysRuns::InstallBuilder | AlwaysRuns::Configured) => {}
                Err(_) => return Err(AlwaysRuns::NeedAlwaysRuns),
            }
        }
        Ok(())
    }
}

/// Whether `job` is a CircleCI approval job (`circleci: { type: approval }`).
pub(crate) fn is_approval(job: &Job) -> bool {
    job.circleci
        .as_ref()
        .and_then(|block| block.get("type"))
        .and_then(serde_yaml::Value::as_str)
        == Some("approval")
}

#[cfg(test)]
mod tests;
