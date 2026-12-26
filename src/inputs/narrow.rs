//! Which toolchain families' lockfiles and pins a job hashes, and why. Every job hashes every
//! family's unless it lists `toolchains`.
//!
//! The list is the user's statement, as `inputs` is: the job then hashes the families of its
//! modules, those it lists, and those whose commands or setup actions its steps name ([`scan`],
//! which only adds). cigen doesn't check the list. If a tool the job runs starts another
//! toolchain's tool unseen (a package script that runs `cargo`, a cargo alias, `bin/rails
//! assets:precompile` running `yarn`), the job skips when that toolchain's lockfile changes.
//!
//! A top-level default that inferred each job's toolchains from its commands was tried and
//! dropped (#348, `internal_docs/DIRECTION.md`): every program it knew had a way to start
//! another toolchain.

use super::families::{FAMILIES, Family, family};
use crate::schema::Job;
use std::collections::BTreeMap;

pub mod texts;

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
    pub choices: Vec<Choice>,
}

impl Narrowing {
    /// Whether the job hashes `path`, one of the pins and lockfiles in the project root.
    pub fn hashes(&self, path: &str) -> bool {
        super::families::of_file(path).is_none_or(|family| self.includes(family.name))
    }

    /// Each family's choice, for a job that narrowed; nothing for one that hashes every family,
    /// so its explained inputs, and the hash, stay as they were before narrowing existed.
    pub fn reported(self) -> Vec<Choice> {
        if self.narrowed {
            self.choices
        } else {
            Vec::new()
        }
    }

    /// Whether the job hashes the files of `family`. A job that chose nothing hashes every
    /// family's.
    pub fn includes(&self, family: &str) -> bool {
        self.choices.is_empty() || (self.choices.iter()).any(|c| c.family == family && c.included)
    }
}

/// The families `job` hashes. `texts` are the texts to look for a family's command in: the
/// steps' strings, the scripts and local actions they name, and `package.json` scripts (see
/// [`texts::gather`]).
pub fn choose(job: &Job, texts: &[(String, String)]) -> Narrowing {
    if job.no_toolchains() {
        return choose_none(job, texts);
    }
    let narrowed = !job.toolchains.is_empty();
    let mut used: BTreeMap<&str, String> = BTreeMap::new();
    for module in &job.modules {
        if let Ok(spec) = crate::modules::spec(&module.name)
            && !spec.family.is_empty()
        {
            (used.entry(spec.family)).or_insert_with(|| format!("module `{}`", module.name));
        }
    }
    let listed = match &job.toolchains_from {
        Some(from) => format!("`toolchains` from {from}"),
        None => "the job's `toolchains`".to_string(),
    };
    for name in &job.toolchains {
        if let Some(family) = family(name) {
            (used.entry(family.name)).or_insert_with(|| listed.clone());
        }
    }
    if narrowed {
        for (family, found) in scan(texts) {
            used.entry(family).or_insert(found);
        }
    }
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
                reason: "every toolchain (the default)".to_string(),
            },
        })
        .collect();
    Narrowing { narrowed, choices }
}

/// The families a job with `toolchains: none` hashes: none, but for a family a module or a
/// command in `texts` uses whose pin the job's `inputs` don't list. `cigen validate` refuses
/// that for the steps it reads; `texts` also holds the scripts they name and package scripts,
/// so a toolchain found only there is hashed rather than dropped.
fn choose_none(job: &Job, texts: &[(String, String)]) -> Narrowing {
    let mut used: BTreeMap<&str, String> = BTreeMap::new();
    for module in &job.modules {
        if let Ok(spec) = crate::modules::spec(&module.name)
            && !spec.family.is_empty()
        {
            (used.entry(spec.family)).or_insert_with(|| format!("module `{}`", module.name));
        }
    }
    for (family, found) in scan(texts) {
        used.entry(family).or_insert(found);
    }
    let choices = FAMILIES
        .iter()
        .map(|family| match used.get(family.name) {
            Some(reason) if !pin_listed(job, family.name) => Choice {
                family: family.name,
                included: true,
                reason: format!("{reason}, though the job says `toolchains: none`: its pin isn't among the job's `inputs`"),
            },
            Some(reason) => Choice {
                family: family.name,
                included: false,
                reason: format!("`toolchains: none`: {reason} uses it, and the job's `inputs` list its pin"),
            },
            None => Choice {
                family: family.name,
                included: false,
                reason: "`toolchains: none`".to_string(),
            },
        })
        .collect();
    Narrowing {
        narrowed: true,
        choices,
    }
}

/// The pins of `family` (its files that aren't lockfiles), in the project root.
pub fn pins(family: &str) -> Vec<&'static str> {
    super::families::family(family)
        .map(|family| {
            (family.files.iter().copied())
                .filter(|file| super::TOOLCHAIN_PINS.contains(file))
                .collect()
        })
        .unwrap_or_default()
}

/// Whether the job's own `inputs` name one of `family`'s pins by its path (`/rust-toolchain.toml`
/// or `rust-toolchain.toml`), and no exclude matches it: a glob that happens to match one doesn't
/// count as naming it, and an exclude that matches it (`'*.toml'`) leaves it out.
pub fn pin_listed(job: &Job, family: &str) -> bool {
    let named = |pin: &str| {
        (job.inputs.include.iter())
            .any(|pattern| pattern.strip_prefix('/').unwrap_or(pattern) == pin)
    };
    let excluded = |pin: &str| {
        (job.inputs.exclude.iter()).any(|pattern| crate::pathspec::matches(pattern, pin))
    };
    pins(family).iter().any(|pin| named(pin) && !excluded(pin))
}

/// Each family a command or setup action of which stands in `texts` (each with where it's
/// from), and where. Plain matching on word boundaries, not a parse: `yarn` counts wherever it
/// stands (behind `sudo`, in a comment, in `setup-node`'s name), since a family too many only
/// costs a rerun.
pub fn scan(texts: &[(String, String)]) -> BTreeMap<&'static str, String> {
    let mut found = BTreeMap::new();
    for (origin, text) in texts {
        let lower = text.to_ascii_lowercase();
        for family in FAMILIES {
            if found.contains_key(family.name) {
                continue;
            }
            let action = SETUP_ACTIONS
                .iter()
                .filter(|(_, name)| *name == family.name)
                .map(|(action, _)| *action);
            // An action's owner and repository match in any case, as GitHub resolves them
            // (#668); a command only as written.
            let word = (family.commands.iter().chain(family.tasks).copied())
                .find(|word| holds_word(text, word))
                .or_else(|| action.into_iter().find(|word| holds_word(&lower, word)));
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

#[cfg(test)]
mod tests {
    use super::scan;

    #[test]
    fn a_setup_action_counts_whatever_its_case() {
        // GitHub resolves an action's owner and repository in any case (#668).
        for uses in ["actions/setup-python@v5", "Actions/Setup-Python@v5"] {
            let found = scan(&[("a step".to_string(), format!("uses: {uses}"))]);
            assert!(found.contains_key("python"), "{uses}: {found:?}");
        }
    }
}
