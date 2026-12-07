//! Which toolchain families' lockfiles and pins a job hashes, and why. Every job hashes every
//! family's unless it narrows.
//!
//! A job narrows by its own statement: `narrow_inputs: true`, or a `toolchains:` list. That is
//! a contract, as `inputs` is: the job then hashes the families of its modules, those it lists,
//! and those whose commands its steps name ([`scan`], which only adds). If a tool it runs starts
//! another toolchain's tool unseen (`bin/rails assets:precompile` runs `yarn`), it skips when
//! that toolchain's lockfile changes, unless `toolchains` lists it.
//!
//! The top-level `narrow_inputs: true` is a default nobody stated for one job, so it narrows a
//! job only when cigen knows every program the job runs: a family's own command, or one that
//! starts nothing else ([`STARTS_NOTHING`]). A job that runs anything else (a project script,
//! `make`, a task runner, an action cigen doesn't know) keeps every family, and
//! [`not_narrowed`] says so.

use super::families::{FAMILIES, Family, family};
use crate::schema::{CigenConfig, Job, Step};
use std::collections::{BTreeMap, BTreeSet};

mod commands;
mod known;
mod lists;
mod managers;
mod scripts;
pub mod texts;
mod trust;

use known::{SETUP_ACTIONS, unknown};

/// Whether a job hashes one family's files, and why.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Choice {
    pub family: &'static str,
    pub included: bool,
    pub reason: String,
}

/// A job's families, and whether it narrowed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Narrowing {
    pub narrowed: bool,
    /// Under the top-level default, why this job keeps every family.
    pub kept: Option<String>,
    pub choices: Vec<Choice>,
}

impl Narrowing {
    /// Whether the job hashes `path`, one of the pins and lockfiles in the project root.
    pub fn hashes(&self, path: &str) -> bool {
        super::families::of_file(path).is_none_or(|family| self.includes(family.name))
    }

    /// Whether the job hashes the files of `family`. A job that chose nothing hashes every
    /// family's.
    pub fn includes(&self, family: &str) -> bool {
        self.choices.is_empty() || (self.choices.iter()).any(|c| c.family == family && c.included)
    }
}

/// What a job's steps hold, for [`choose`].
pub struct Seen<'a> {
    /// The steps of the job and of the commands it uses.
    pub steps: Vec<&'a Step>,
    /// The program each command of their scripts runs (`strict_programs`).
    pub programs: &'a BTreeSet<Vec<String>>,
    /// A script the strict grammar doesn't read.
    pub unread: bool,
    /// A step changes directory (`cd`, `working-directory`), so a package script it runs may
    /// be another `package.json`'s.
    pub moves: bool,
    /// The project root.
    pub root: &'a std::path::Path,
    /// Every text to look for a family's command in: the steps' strings, the scripts and local
    /// actions they name, and `package.json` scripts (see [`scan`]).
    pub texts: Vec<(String, String)>,
}

/// The families `job` hashes.
pub fn choose(config: &CigenConfig, job: &Job, seen: &Seen) -> Narrowing {
    let stated = job.narrow_inputs == Some(true)
        || (job.narrow_inputs.is_none() && !job.toolchains.is_empty());
    let by_default = config.narrow_inputs && job.narrow_inputs.is_none() && !stated;
    let (kept, trusted) = match by_default.then(|| unknown(config, job, seen)) {
        Some(Err(why)) => (Some(why), Vec::new()),
        Some(Ok(trusted)) => (None, trusted),
        None => (None, Vec::new()),
    };
    let narrowed = stated || (by_default && kept.is_none());
    let mut used: BTreeMap<&str, String> = BTreeMap::new();
    for module in &job.modules {
        if let Ok(spec) = crate::modules::spec(&module.name)
            && !spec.family.is_empty()
        {
            (used.entry(spec.family)).or_insert_with(|| format!("module `{}`", module.name));
        }
    }
    for name in &job.toolchains {
        if let Some(family) = family(name) {
            (used.entry(family.name)).or_insert_with(|| "the job's `toolchains`".to_string());
        }
    }
    if narrowed {
        for (family, found) in scan(&seen.texts) {
            used.entry(family).or_insert(found);
        }
    }
    // Under the default, a build or test command runs project code cigen trusts to start no
    // other toolchain's tool: say so where the user reads why.
    for (family, command) in trusted {
        let trust = format!("`{command}` is trusted to start only {family} tools");
        used.entry(family)
            .and_modify(|reason| {
                if !reason.contains("trusted") {
                    *reason = format!("{reason}; {trust}");
                }
            })
            .or_insert(trust);
    }
    let every = match (&kept, job.narrow_inputs) {
        (Some(why), _) => {
            format!("every toolchain: the top-level `narrow_inputs` leaves this job alone ({why})")
        }
        (None, Some(false)) => "every toolchain: `narrow_inputs: false`".to_string(),
        _ => "every toolchain (the default)".to_string(),
    };
    let choices = FAMILIES
        .iter()
        .map(|family| match used.get(family.name) {
            Some(reason) => Choice {
                family: family.name,
                included: true,
                reason: reason.clone(),
            },
            None if narrowed => Choice {
                family: family.name,
                included: false,
                reason:
                    "narrowed away: no module, `toolchains` entry or command of the job names it"
                        .to_string(),
            },
            None => Choice {
                family: family.name,
                included: true,
                reason: every.clone(),
            },
        })
        .collect();
    Narrowing {
        narrowed,
        kept,
        choices,
    }
}

/// Each family a command or setup action of which stands in `texts` (each with where it's
/// from), and where. Plain matching on word boundaries, not a parse: `yarn` counts wherever it
/// stands (behind `sudo`, in a comment, in `setup-node`'s name), since a family too many only
/// costs a rerun.
pub fn scan(texts: &[(String, String)]) -> BTreeMap<&'static str, String> {
    let mut found = BTreeMap::new();
    for (origin, text) in texts {
        for family in FAMILIES {
            if found.contains_key(family.name) {
                continue;
            }
            let action = SETUP_ACTIONS
                .iter()
                .filter(|(_, name)| *name == family.name)
                .map(|(action, _)| *action);
            let word = (family.commands.iter().chain(family.tasks).copied())
                .chain(action)
                .find(|word| holds_word(text, word));
            if let Some(word) = word {
                found.insert(family.name, format!("`{word}` in {origin}"));
            }
        }
    }
    found
}

/// Whether `word` stands in `text` with no letter, digit or `_` on either side.
pub(super) fn holds_word(text: &str, word: &str) -> bool {
    let inside = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(word).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(inside)
            && !text[at + word.len()..].chars().next().is_some_and(inside)
    })
}

/// Whether a step changes directory: a `cd` or `pushd` among `programs`, or a working
/// directory on a step.
pub fn moves(steps: &[&Step], programs: &BTreeSet<Vec<String>>) -> bool {
    let cd = (programs.iter()).any(|command| matches!(command[0].as_str(), "cd" | "pushd"));
    cd || steps.iter().any(|step| {
        serde_json::to_string(step).is_ok_and(|text| {
            text.contains("\"working-directory\"") || text.contains("\"working_directory\"")
        })
    })
}

/// The family names a job's `toolchains` may hold.
pub fn names() -> Vec<&'static str> {
    FAMILIES.iter().map(|family: &Family| family.name).collect()
}

/// The code of the [`not_narrowed`] warning.
pub const WARNING_CODE: &str = "narrow_inputs_left_a_job_alone";

/// Under the top-level `narrow_inputs: true`, one warning naming each job it leaves with every
/// toolchain's files, and why: nobody stated what those jobs' programs use.
pub fn not_narrowed(config: &CigenConfig, project_root: &std::path::Path) -> Vec<String> {
    if !config.narrow_inputs {
        return Vec::new();
    }
    let kept: Vec<String> = (config.jobs.keys())
        .filter_map(|id| match super::derive(config, id, project_root) {
            Ok(derived) => Some(format!("`{id}` ({})", derived.narrowing.kept?)),
            // A matrix job whose module needs an entry's value is read one entry at a time.
            Err(_) if config.jobs[id].matrix.is_some() => Some(format!(
                "`{id}` (a matrix job cigen reads one entry at a time: `cigen explain {id} --matrix '<entry>'` says)"
            )),
            Err(error) => Some(format!("`{id}` (cigen couldn't read its inputs: {error})")),
        })
        .collect();
    if kept.is_empty() {
        return Vec::new();
    }
    vec![format!(
        "`narrow_inputs: true` leaves {} with every toolchain's lockfiles and pins: {}. cigen can't tell which toolchains those programs use; if a job uses only some, say so on the job with `toolchains: [ruby]` (or `narrow_inputs: true`, for its modules' and the ones its steps name), or set `narrow_inputs: false` on it to keep them all",
        if kept.len() == 1 {
            "this job"
        } else {
            "these jobs"
        },
        kept.join(", ")
    )]
}
