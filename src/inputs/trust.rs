//! `trust_inputs` and `strict_inputs`: what becomes of a step cigen refuses to read.
//!
//! When cigen can't read all of a step (its script, a `uses:` it can't place, a variable it sets),
//! it can't tell what the job depends on. Each such refusal comes from one place in the config,
//! its [`Origin`]: a step of the job or of a command it uses, or one of the job's own keys (a
//! variable set in an `env:`). What becomes of it ([`Handling`]):
//!
//! - **trusted**: the step holds `trust_inputs: "<reason>"`, or the job's `trust_inputs:` names
//!   the key. Like an `unsafe` block, it skips the checker there: the refusal is a note, and the
//!   step, and what it leaves behind that cigen can't follow (`report::UNFOLLOWED`), is taken as
//!   covered by the job's inputs and what cigen detects. What cigen follows in it (named writes,
//!   links) is carried to later steps as from any step.
//! - **refused**: under `strict_inputs` (the default), with no trust, the job runs every time,
//!   and `generate` and `validate` fail with an error that says where the fix goes
//!   ([`report`]). A refusal never lets a job skip.
//! - **set aside**: with `strict_inputs: false`, a warning, and the job hashes its inputs and what
//!   cigen detects, so it can skip.
//!
//! The reason and the step's whole definition are in the job's hash: editing either reruns it.

pub mod report;

use crate::schema::{CigenConfig, Job};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Where a refusal comes from, and where its fix goes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Origin {
    /// Its key path in the config (`workflows.ci.jobs.test.steps.3`), for the error's location
    pub at: Vec<String>,
    /// How messages name it: `` step 3 `Link gems` ``, `` step 0 (`make lint`) of command `setup` ``
    pub label: String,
    /// What can trust it
    pub fix: Fix,
    /// The reason its `trust_inputs` gives, when it's trusted
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trusted: Option<String>,
}

/// What can trust a refusal's origin.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Fix {
    /// `trust_inputs:` on the step, beside its `run:` or `uses:`
    Step,
    /// The job's `trust_inputs:` mapping, under this key (`env.HOME`)
    JobKey(String),
    /// Nothing: only `strict_inputs: false`, or a rewrite (a step that calls a command, a
    /// parallel group, a command parameter's default)
    Nothing,
}

/// Whether the refusal `why` says a step runs a file cigen never saw (one the job wrote, a
/// temporary directory's, a link's target, what a pipe hands a program), or leaves outside the
/// project what can differ between runs with the same hash (a download or an in-place edit
/// there, #564): such a step makes the job run every time even under `strict_inputs: false`
/// (#626).
pub fn runs_unseen(why: &str) -> bool {
    super::paths::runs_unseen(why) || super::paths::leaves_outside(why)
}

/// What became of a refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Handling {
    /// `trust_inputs` covers it: a note
    Trusted,
    /// Under `strict_inputs`, with no trust: the job runs every time, and generating fails
    Refused,
    /// With `strict_inputs: false`: a warning, and the job can skip
    SetAside,
    /// With `strict_inputs: false`, a refusal that says the step runs a file cigen never saw (a
    /// download, a link's target): no text cigen can't read, so the job runs every time (#626)
    Unseen,
}

impl Handling {
    /// Whether the job runs every time for it.
    pub fn always_runs(self) -> bool {
        matches!(self, Handling::Refused | Handling::Unseen)
    }
}

/// One thing cigen refused, where it came from and what became of it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Refusal {
    pub origin: Origin,
    /// What cigen refused, as the strict grammar or the walk says it
    pub why: String,
    pub handling: Handling,
}

/// The longest first line a label shows for a step with no name.
const LONGEST: usize = 60;

/// A job's `strict_inputs` and the keys its `trust_inputs:` trusts.
#[derive(Debug, Clone, Default)]
pub(crate) struct Policy {
    /// A refusal no trust covers is an error (`true`), or set aside with a warning (`false`)
    pub strict: bool,
    /// The job's own `trust_inputs:` mapping: a reason for each key (`env.HOME`)
    pub job_keys: BTreeMap<String, String>,
    /// The job's key path (`workflows.ci.jobs.test`)
    pub job_at: Vec<String>,
}

impl Policy {
    /// The policy of `job`, `job_id` in `config`.
    pub fn of(config: &CigenConfig, job_id: &str, job: &Job) -> Self {
        let workflow = job.workflow.clone().unwrap_or_default();
        let job_keys = (job.trust_inputs.iter())
            .filter_map(|(key, reason)| Some((key.clone(), reason.as_str()?.trim().to_string())))
            .filter(|(_, reason)| !reason.is_empty())
            .collect();
        Self {
            strict: strict(config, job),
            job_keys,
            job_at: ["workflows", &workflow, "jobs", job_id]
                .map(String::from)
                .to_vec(),
        }
    }

    /// What becomes of a refusal from `origin`.
    pub fn handling(&self, origin: &Origin) -> Handling {
        if origin.trusted.is_some() {
            Handling::Trusted
        } else if self.strict {
            Handling::Refused
        } else {
            Handling::SetAside
        }
    }

    /// What becomes of `why`, refused in `origin`: as [`Policy::handling`], but a step set aside
    /// that cigen knows runs a file it never saw makes the job run every time.
    pub fn handling_of(&self, origin: &Origin, why: &str) -> Handling {
        match self.handling(origin) {
            Handling::SetAside if runs_unseen(why) => Handling::Unseen,
            handling => handling,
        }
    }

    /// The origin of the job key `key` (`env.HOME`), set at `at`.
    pub fn job_key(&self, key: &str, at: Vec<String>) -> Origin {
        Origin {
            at,
            label: format!("`{key}`"),
            fix: Fix::JobKey(key.to_string()),
            trusted: self.job_keys.get(key).cloned(),
        }
    }
}

/// Whether `job` is strict: its own `strict_inputs`, else its workflow's, else the project's,
/// else true.
pub fn strict(config: &CigenConfig, job: &Job) -> bool {
    let workflow = (job.workflow.as_ref())
        .and_then(|name| config.workflows.get(name))
        .and_then(|workflow| workflow.strict_inputs);
    job.strict_inputs
        .or(workflow)
        .or(config.strict_inputs)
        .unwrap_or(true)
}

/// Where a step is: one of a job's (`at` is the job's key path), or of a command.
#[derive(Debug, Clone)]
pub(crate) enum Owner<'a> {
    Job(&'a [String]),
    Command(&'a str),
}

/// The origin of the step `step`, at `index` of `owner`'s steps.
pub(crate) fn step_origin(owner: &Owner, index: usize, step: &Value) -> Origin {
    let (mut at, of) = match owner {
        Owner::Job(job) => (job.to_vec(), String::new()),
        Owner::Command(name) => (
            vec!["commands".to_string(), name.to_string()],
            format!(" of command `{name}`"),
        ),
    };
    at.extend(["steps".to_string(), index.to_string()]);
    origin_of(at, format!("step {index} {}{of}", label(step)), step)
}

/// The origin of step `index` inside the CircleCI `branch` (`when` or `unless`) of the step whose
/// origin is `outer` (#768): its own, so its `trust_inputs` covers it alone.
pub(crate) fn branch_origin(outer: &Origin, branch: &str, index: usize, step: &Value) -> Origin {
    let mut at = outer.at.clone();
    at.extend([branch.to_string(), "steps".to_string(), index.to_string()]);
    let label = format!(
        "step {index} {} inside the `{branch}:` of {}",
        label(step),
        outer.label
    );
    origin_of(at, label, step)
}

fn origin_of(at: Vec<String>, label: String, step: &Value) -> Origin {
    let map = step.as_object();
    let holds = map.is_some_and(|map| map.contains_key("run") || map.contains_key("uses"));
    let trusted = map
        .filter(|_| holds)
        .and_then(|map| map.get("trust_inputs")?.as_str())
        .map(str::trim)
        .filter(|reason| !reason.is_empty())
        .map(str::to_string);
    Origin {
        at,
        label,
        fix: if holds { Fix::Step } else { Fix::Nothing },
        trusted,
    }
}

/// A CircleCI `when:` or `unless:` step's branch and the steps it holds: `- when: { condition,
/// steps: [...] }`, the step's only key.
pub(crate) fn branch(step: &Value) -> Option<(&str, &Vec<Value>)> {
    let map = step.as_object().filter(|map| map.len() == 1)?;
    let (name, body) = map.iter().next()?;
    if !matches!(name.as_str(), "when" | "unless") {
        return None;
    }
    Some((name.as_str(), body.get("steps")?.as_array()?))
}

/// A step's label: its `name` (on the step or inside `run:`), else its `uses:` or its script's
/// first line, in backticks (`` `Link gems` ``, `` (`make lint`) ``).
pub(crate) fn label(step: &Value) -> String {
    let Some(map) = step.as_object() else {
        return format!(
            "(`{}`)",
            short(
                &step
                    .as_str()
                    .map_or_else(|| step.to_string(), str::to_string)
            )
        );
    };
    let inner = map.get("run").and_then(Value::as_object);
    let name = (map.get("name"))
        .or_else(|| inner.and_then(|run| run.get("name")))
        .and_then(Value::as_str);
    if let Some(name) = name {
        return format!("`{name}`");
    }
    if let Some(Value::String(uses)) = map.get("uses") {
        return format!("(`uses: {uses}`)");
    }
    format!("(`{}`)", short(&first_line(map)))
}

/// The first line of a step's script, or the keys of a step without one.
fn first_line(map: &Map<String, Value>) -> String {
    let inner = map.get("run").and_then(Value::as_object);
    let script = (map.get("run").and_then(Value::as_str))
        .or_else(|| inner.and_then(|run| run.get("command")?.as_str()));
    match script {
        Some(script) => script
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or_default()
            .to_string(),
        None => {
            let keys: Vec<&str> = map.keys().map(String::as_str).collect();
            format!("- {}", keys.join(", "))
        }
    }
}

/// `line` with its blanks collapsed, cut short past [`LONGEST`] characters.
fn short(line: &str) -> String {
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(LONGEST) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line,
    }
}

/// The command a step calls, when it's a call: `- setup` or `- setup: {…}`.
pub(crate) fn called_command<'a>(config: &CigenConfig, step: &'a Value) -> Option<&'a str> {
    let name = match step {
        Value::String(name) => name.as_str(),
        Value::Object(map) if map.len() == 1 => map.keys().next()?.as_str(),
        _ => return None,
    };
    config.commands.contains_key(name).then_some(name)
}

/// The first step (or job key) of `job_id` cigen refuses with no trust, as a message names it:
/// `` step 0 `Lint` (at workflows.ci.jobs.lint.steps.0): <why> ``. For a job left without a
/// skip flow by it, which the jobs that need it name (#614).
pub fn first_refused(config: &CigenConfig, job_id: &str) -> Option<String> {
    let (refusals, _) = crate::inputs::refusals(config, job_id, None).ok()?;
    let refusal = (refusals.into_iter()).find(|refusal| refusal.handling.always_runs())?;
    Some(format!(
        "{} (at {}): {}",
        refusal.origin.label,
        refusal.origin.at.join("."),
        refusal.why
    ))
}

/// A matrix job's steps as the config wrote them, with the commands put in that read the matrix
/// as each instance has them (`orchestrator::job_instances`), so position for position like an
/// instance's: its steps take their origins from these. Empty for any other job.
pub(crate) fn written_steps(config: &CigenConfig, job_id: &str, job: &Job) -> Vec<Value> {
    let Some(written) = config.jobs.get(job_id) else {
        return Vec::new();
    };
    let written = written.matrix_source.as_deref().unwrap_or(written);
    if written.matrix.is_none() {
        return Vec::new();
    }
    let inlined = crate::orchestrator::inline_matrix_commands(written, &config.commands);
    let Some(inlined) = inlined
        .ok()
        .filter(|inlined| inlined.steps.len() == job.steps.len())
    else {
        return Vec::new();
    };
    (inlined.steps.iter())
        .filter_map(|step| serde_json::to_value(step).ok())
        .collect()
}
