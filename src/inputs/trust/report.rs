//! What `generate` and `validate` say about refusals: an error for each step or key refused under
//! `strict_inputs` with no `trust_inputs`, saying where the fix goes; a warning for each one set
//! aside with `strict_inputs: false`; and a warning for a `trust_inputs` that covers nothing.

use super::{Fix, Handling, Origin};
use crate::config::{ConfigError, ErrorCode};
use crate::schema::CigenConfig;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The key, on a step or a job.
const KEY: &str = "trust_inputs";

/// The code of the warning for a refusal set aside (`strict_inputs: false`).
pub const SET_ASIDE: &str = "step_set_aside";
/// The code of the warning for a `trust_inputs` that covers no refusal.
pub const UNNEEDED: &str = "trust_inputs_unneeded";

/// The line to paste beside a step's `run:` or `uses:`.
pub const PASTE: &str =
    "trust_inputs: \"<why this step's effects are covered by the job's inputs>\"";

/// What a trusted step leaves unfollowed, and what that asks of the job's `inputs`.
pub const UNFOLLOWED: &str = "A trusted step is still read where cigen can, before and after what it refuses: \
                              the files it names are hashed, and files it writes by name and links it makes are \
                              carried to later steps as from any step. cigen stops following where it changes \
                              directory (it's taken not to move), settings it changes for later programs (a file \
                              such as `/etc/apt/…` or `~/.bashrc`, `$GITHUB_ENV`, `$GITHUB_PATH`, `$BASH_ENV`), \
                              files it writes whose names cigen can't see, git hooks it may install, and scripts, \
                              programs, local actions and build contexts it uses that cigen can't name. Declare in \
                              the job's `inputs` every project file the step then reads or runs.";

/// What a network fetch at its latest version needs instead of a trust.
const NETWORK: &str = "A step that fetches code or data at its latest version (a `git clone` of another \
                       repository, a task that pulls plugins, a download of \"latest\") has no honest reason: \
                       nothing in the inputs covers a remote change, so set `always_run: true` on the job instead.";

/// What to change for a refusal the strict grammar doesn't give a hint for
/// (`crate::inputs::refusal_hint`): the first entry whose key it holds.
const ADVICE: &[(&str, &str)] = &[
    (
        "a program another one runs",
        "Set it to a program by name (`RUSTC_WRAPPER=sccache`) or one outside the checkout: a program cargo, go or a compiler runs from the project is a script cigen can't see named. Run a project script by its path in the step instead.",
    ),
    (
        "an expression",
        "Pass the value in through the step's `env:` and use the variable where it can't name a script.",
    ),
    (
        "whose text goes into a system file",
        "Commit the file the text comes from, name it from where the command runs, and write nothing into it earlier in the job, as in `cat ci/hosts | sudo tee -a /etc/hosts`.",
    ),
    (
        "a script the step runs",
        "Commit the script in the project and run it by its path from there, as in `sh tools/check.sh`; or add `trust_inputs` to the step and list the script's source in the job's `inputs`.",
    ),
    (
        "a `..` after a symbolic link",
        "Write the path without `..` past the link, to the directory it means.",
    ),
];

/// What to change for any other refusal.
pub(crate) const GENERAL: &str = "Name each script literally (`sh tools/check.sh`), or move the logic into a script file the step names.";

/// What to change so cigen reads what it refused in `entry`.
pub(crate) fn advice(entry: &str) -> &'static str {
    // Blamed on the step that left it, the later step's refusal decides (`steps::origins`).
    let entry = entry.rsplit_once(LATER).map_or(entry, |(_, later)| {
        later.split_once(" holds ").map_or(later, |(_, why)| why)
    });
    crate::inputs::refusal_hint(entry).unwrap_or_else(|| {
        ADVICE
            .iter()
            .find(|(key, _)| entry.contains(key))
            .map_or(GENERAL, |(_, advice)| advice)
    })
}

/// What a refusal blamed on the earlier step that left it says before the later step's.
pub(crate) const LATER: &str = ", so cigen can't tell what the steps after it run: ";

/// The refusals of every job of `config`, read with the project at `root`.
pub struct Report {
    /// One for each step or key refused under `strict_inputs` with no trust
    pub errors: Vec<ConfigError>,
    /// `(code, message)`: each refusal set aside, then each `trust_inputs` that covers nothing
    pub warnings: Vec<(&'static str, String)>,
}

/// What each origin refused, and in which jobs.
#[derive(Default)]
struct Found {
    jobs: BTreeSet<String>,
    why: BTreeSet<String>,
}

/// Reads every job's steps and keys with the project at `root`.
pub fn check(config: &CigenConfig, root: &Path) -> Report {
    let mut refused: BTreeMap<Origin, Found> = BTreeMap::new();
    let mut set_aside: BTreeMap<Origin, Found> = BTreeMap::new();
    let mut trusted: BTreeMap<Origin, BTreeSet<String>> = BTreeMap::new();
    let mut covered: BTreeSet<Origin> = BTreeSet::new();
    let mut errors = Vec::new();
    for (job_id, job) in &config.jobs {
        if runs_every_time(config, job_id, job) {
            continue;
        }
        let (refusals, seen) = match crate::inputs::refusals(config, job_id, Some(root)) {
            Ok(found) => found,
            // A job whose steps can't be read is left to the errors that say so.
            Err(_) => continue,
        };
        // A key the job's `trust_inputs:` names that it doesn't set at all.
        let policy = super::Policy::of(config, job_id, job);
        for key in policy.job_keys.keys() {
            let set = (seen.iter()).any(|origin| origin.fix == Fix::JobKey(key.clone()));
            if !set {
                let at = [policy.job_at.as_slice(), &[KEY.to_string(), key.clone()]].concat();
                trusted
                    .entry(policy.job_key(key, at))
                    .or_default()
                    .insert(job_id.clone());
            }
        }
        for origin in seen {
            trusted.entry(origin).or_default().insert(job_id.clone());
        }
        for refusal in refusals {
            let found = match refusal.handling {
                Handling::Trusted => {
                    covered.insert(refusal.origin);
                    continue;
                }
                Handling::Refused => refused.entry(refusal.origin).or_default(),
                Handling::SetAside => set_aside.entry(refusal.origin).or_default(),
                // The job runs every time, and `job_never_skips` says why.
                Handling::Unseen => continue,
            };
            found.jobs.insert(job_id.clone());
            found.why.insert(refusal.why);
        }
    }
    for (origin, found) in &refused {
        errors.push(error(config, origin, found));
    }
    let mut warnings = Vec::new();
    for (origin, found) in &set_aside {
        warnings.push((
            SET_ASIDE,
            format!(
                "{} is set aside (`strict_inputs: false`): {} ({}), so {} on the inputs and what cigen \
                 detects, as if it changed nothing they don't cover",
                whose(config, origin, &found.jobs),
                match found.why.iter().all(|entry| entry.contains(LATER)) {
                    true => "cigen can't follow what it leaves for later steps",
                    false => "cigen can't read all of it",
                },
                found.why.iter().cloned().collect::<Vec<_>>().join("; "),
                jobs(&found.jobs, "skips", "skip"),
            ),
        ));
    }
    for (origin, jobs) in &trusted {
        if covered.contains(origin) {
            continue;
        }
        let message = match &origin.fix {
            Fix::JobKey(key) => format!(
                "{}'s `trust_inputs` names `{key}`, which cigen doesn't refuse there: remove it",
                job_names(jobs)
            ),
            _ => format!(
                "{} has `trust_inputs`, but cigen reads all of it: remove it",
                whose(config, origin, jobs)
            ),
        };
        warnings.push((UNNEEDED, message));
    }
    Report { errors, warnings }
}

/// Whether `job` runs on every commit by design, whatever its steps: it has no `inputs`, sets
/// `always_run`, builds cigen itself or calls a reusable workflow. A step cigen refuses there
/// can't make it skip, so it's no error (the job still has no hash it can trust, and generate
/// says why it always runs).
fn runs_every_time(config: &CigenConfig, job_id: &str, job: &crate::schema::Job) -> bool {
    let id = job.config_id.as_deref().unwrap_or(job_id);
    job.inputs.is_empty()
        || job.always_run
        || config.cigen_install.job() == Some(id)
        || crate::schema::is_reusable_caller(job)
}

/// The error for `origin`, refused in `found.jobs`.
fn error(config: &CigenConfig, origin: &Origin, found: &Found) -> ConfigError {
    let why: Vec<String> = found.why.iter().cloned().collect();
    // A step blamed only for what later steps hold is one cigen reads, but can't follow (#595).
    let message = if why.iter().all(|entry| entry.contains(LATER)) {
        format!(
            "{}: cigen can't follow what it leaves for later steps: {}",
            whose(config, origin, &found.jobs),
            why.join("; ")
        )
    } else {
        format!(
            "{}: cigen can't read all of it, so it can't tell what {} on: {}",
            whose(config, origin, &found.jobs),
            jobs(&found.jobs, "depends", "depend"),
            why.join("; ")
        )
    };
    // A step that runs a file cigen never saw isn't set aside: the job would run every time.
    let aside = if why.iter().all(|entry| super::runs_unseen(entry)) {
        "\n    (`strict_inputs: false` doesn't set aside a step that runs a file cigen never saw, or that \
         downloads or edits a file outside the project: the job runs every time.)"
    } else {
        "\n    or set `strict_inputs: false` (for the job or the project) to set it aside with a warning."
    };
    let trust = match &origin.fix {
        Fix::Step => format!(
            "If its effects are covered by the job's inputs, add beside its `run:` or `uses:`\n      \
             {PASTE}{aside}\n    {UNFOLLOWED}"
        ),
        Fix::JobKey(key) => format!(
            "If what it changes is covered by the job's inputs, add to the job\n      \
             trust_inputs: {{ {key}: \"<why it's covered by the job's inputs>\" }}\n    or set \
             `strict_inputs: false` (for the job or the project) to set it aside with a warning."
        ),
        Fix::Nothing => "Move what it runs into a `run:` or `uses:` step, which can hold `trust_inputs`, or set \
                         `strict_inputs: false` (for the job or the project) to set it aside with a warning."
            .to_string(),
    };
    let hints: BTreeSet<&str> = why.iter().map(|entry| advice(entry)).collect();
    let hints: Vec<&str> = hints.into_iter().collect();
    ConfigError::new(ErrorCode::RefusedStep, message)
        .at(&origin.at)
        .suggest(format!(
            "{trust}\n    {NETWORK}\n    To let cigen read it instead: {}",
            hints.join(" ")
        ))
}

/// How a message names `origin`, in `jobs`: the job (and its workflow), then the step or key.
fn whose(config: &CigenConfig, origin: &Origin, jobs: &BTreeSet<String>) -> String {
    match origin.at.first().map(String::as_str) {
        Some("commands") => format!("{} (in {})", origin.label, job_names(jobs)),
        _ => {
            let workflow = (jobs.iter().next())
                .and_then(|job| config.jobs.get(job)?.workflow.clone())
                .unwrap_or_default();
            let key = match &origin.fix {
                Fix::JobKey(key) if key.starts_with("env.") => " set in an `env:`",
                _ => "",
            };
            format!(
                "{} (workflow `{workflow}`), {}{key}",
                job_names(jobs),
                origin.label
            )
        }
    }
}

/// `job `a``, or `jobs `a`, `b``.
fn job_names(jobs: &BTreeSet<String>) -> String {
    let names: Vec<String> = jobs.iter().map(|job| format!("`{job}`")).collect();
    match names.len() {
        1 => format!("job {}", names[0]),
        _ => format!("jobs {}", names.join(", ")),
    }
}

/// `the job <one>`, or `the jobs <many>`.
fn jobs(jobs: &BTreeSet<String>, one: &str, many: &str) -> String {
    match jobs.len() {
        1 => format!("the job {one}"),
        _ => format!("the jobs {many}"),
    }
}
