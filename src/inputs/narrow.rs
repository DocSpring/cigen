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

use super::families::{FAMILIES, Family, family, of_command};
use crate::schema::{CigenConfig, Job, Step};
use std::collections::{BTreeMap, BTreeSet};

pub mod texts;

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
        match super::families::of_file(path) {
            Some(family) => (self.choices.iter()).any(|c| c.family == family.name && c.included),
            None => true,
        }
    }
}

/// Programs that start no other tool: the shell's own commands, the usual file and text tools,
/// downloads, git, and the system's package managers.
const STARTS_NOTHING: &[&str] = &[
    ":",
    "[",
    "[[",
    "apt",
    "apt-get",
    "basename",
    "brew",
    "cat",
    "cd",
    "chmod",
    "chown",
    "cmp",
    "cp",
    "curl",
    "cut",
    "date",
    "df",
    "diff",
    "dirname",
    "dpkg",
    "du",
    "echo",
    "egrep",
    "exit",
    "export",
    "false",
    "fgrep",
    "gh",
    "git",
    "grep",
    "gunzip",
    "gzip",
    "head",
    "id",
    "jq",
    "ln",
    "ls",
    "md5sum",
    "mkdir",
    "mktemp",
    "mv",
    "nproc",
    "popd",
    "printenv",
    "printf",
    "pushd",
    "pwd",
    "read",
    "return",
    "rm",
    "rmdir",
    "sed",
    "set",
    "sha256sum",
    "shasum",
    "sleep",
    "sort",
    "tail",
    "tar",
    "tee",
    "test",
    "touch",
    "tr",
    "true",
    "uname",
    "uniq",
    "unset",
    "unzip",
    "wait",
    "wc",
    "wget",
    "which",
    "whoami",
    "yq",
    "zip",
];

/// Actions that run nothing of the project's: the checkout, caches, artifacts.
const NEUTRAL_ACTIONS: &[&str] = &[
    "actions/cache",
    "actions/checkout",
    "actions/download-artifact",
    "actions/upload-artifact",
];

/// Actions that set a toolchain up, by the family they belong to.
const SETUP_ACTIONS: &[(&str, &str)] = &[
    ("actions/setup-go", "go"),
    ("actions/setup-java", "java"),
    ("actions/setup-node", "node"),
    ("oven-sh/setup-bun", "node"),
    ("pnpm/action-setup", "node"),
    ("actions/setup-python", "python"),
    ("astral-sh/setup-uv", "python"),
    ("ruby/setup-ruby", "ruby"),
    ("actions-rust-lang/setup-rust-toolchain", "rust"),
    ("dtolnay/rust-toolchain", "rust"),
    ("Swatinem/rust-cache", "rust"),
    ("hashicorp/setup-terraform", "terraform"),
];

/// CircleCI's own steps, which run nothing of the project's.
const NEUTRAL_STEPS: &[&str] = &[
    "add_ssh_keys",
    "attach_workspace",
    "checkout",
    "persist_to_workspace",
    "setup_remote_docker",
    "store_artifacts",
    "store_test_results",
];

/// What a job's steps hold, for [`choose`].
pub struct Seen<'a> {
    /// The steps of the job and of the commands it uses.
    pub steps: Vec<&'a Step>,
    /// The program each command of their scripts runs (`strict_programs`).
    pub programs: &'a BTreeSet<String>,
    /// A script the strict grammar doesn't read.
    pub unread: bool,
    /// Every text to look for a family's command in: the steps' strings, the scripts and local
    /// actions they name, and `package.json` scripts (see [`scan`]).
    pub texts: Vec<(String, String)>,
}

/// The families `job` hashes.
pub fn choose(config: &CigenConfig, job: &Job, seen: &Seen) -> Narrowing {
    let stated = job.narrow_inputs == Some(true)
        || (job.narrow_inputs.is_none() && !job.toolchains.is_empty());
    let by_default = config.narrow_inputs && job.narrow_inputs.is_none() && !stated;
    let kept = if by_default {
        unknown(config, seen)
    } else {
        None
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

/// What the job runs that cigen doesn't know, if anything: the top-level default leaves such a
/// job alone.
fn unknown(config: &CigenConfig, seen: &Seen) -> Option<String> {
    if seen.unread {
        return Some("a script cigen can't read".to_string());
    }
    let task = |program: &str| of_command(program).is_some_and(|f| f.tasks.contains(&program));
    if let Some(program) = (seen.programs.iter()).find(|program| {
        task(program)
            || (of_command(program).is_none() && !STARTS_NOTHING.contains(&program.as_str()))
    }) {
        return Some(format!("it runs `{program}`, which may start any tool"));
    }
    seen.steps.iter().find_map(|step| match step {
        Step::Uses(uses) => {
            let name = uses.uses.split('@').next().unwrap_or(&uses.uses);
            let known = NEUTRAL_ACTIONS.contains(&name)
                || SETUP_ACTIONS.iter().any(|(action, _)| *action == name);
            (!known).then(|| format!("it uses `{name}`, an action that may start any tool"))
        }
        Step::Custom(value) => {
            let name = match value {
                serde_yaml::Value::String(name) => Some(name.as_str()),
                serde_yaml::Value::Mapping(map) => map.keys().next().and_then(|key| key.as_str()),
                _ => None,
            }?;
            let known = NEUTRAL_STEPS.contains(&name) || config.commands.contains_key(name);
            (!known).then(|| format!("it has a `{name}` step, which cigen doesn't read"))
        }
        _ => None,
    })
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
        .filter_map(|id| {
            let why = super::derive(config, id, project_root)
                .ok()?
                .narrowing
                .kept?;
            Some(format!("`{id}` ({why})"))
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
