//! What a compose command takes from its environment. `COMPOSE_FILE` names the compose files
//! when no `-f` does, `COMPOSE_ENV_FILES` the env files when no `--env-file` does, and
//! `COMPOSE_PATH_SEPARATOR` what splits `COMPOSE_FILE`. cigen reads a literal value from the
//! step's `env:` (or a CircleCI step's `environment:`) or from the job's environment, every
//! source each provider merges into it (`steps/job_env.rs`); the step's first, and an earlier
//! step's `$GITHUB_ENV` write would win over the job's. Set anywhere else (such a write, an env
//! file, a value with a variable, providers that disagree, or an environment cigen can't see),
//! it's a value cigen can't know, so the job always runs. The env files compose reads (`.env`
//! from where it runs and from the project folder, and each `--env-file` or `COMPOSE_ENV_FILES`
//! file) fill the compose file's `${X}`, so each one there is an input; one that sets a variable
//! above makes the job always run.

use super::super::super::Walk;
use super::super::super::job_env::Group;
use crate::inputs::paths::resolve_each;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The variable that names the compose files.
const FILE: &str = "COMPOSE_FILE";
/// The variable that names the env files.
const ENV_FILES: &str = "COMPOSE_ENV_FILES";
/// The variable that splits `COMPOSE_FILE`.
const SEPARATOR: &str = "COMPOSE_PATH_SEPARATOR";
/// Every variable compose reads that cigen follows.
const VARIABLES: [&str; 3] = [FILE, ENV_FILES, SEPARATOR];

/// Where one variable comes from for the step being read.
#[derive(Debug, Clone, Default)]
struct Variable {
    /// The job's environment: its value, or None when cigen can't read it.
    job: Option<Option<String>>,
    /// The step's own `env:`, the same way.
    step: Option<Option<String>>,
    /// Whether any step's text (the job's own or a command's) names it, as a write to
    /// `$GITHUB_ENV` would.
    written: bool,
}

/// Where each compose variable comes from for the step being read.
#[derive(Debug, Clone, Default)]
pub(in crate::inputs::steps) struct ComposeEnv(BTreeMap<&'static str, Variable>);

/// The step's own values, to restore after it.
pub(in crate::inputs::steps) type StepValues = Vec<(&'static str, Option<Option<String>>)>;

/// `value` when cigen can read it as written: no variable, expression, substitution or CircleCI
/// parameter (`<< parameters.file >>`).
fn literal(value: Option<&str>) -> Option<String> {
    value
        .filter(|value| !value.is_empty() && !value.contains(['$', '`']) && !value.contains("<<"))
        .map(str::to_string)
}

/// Whether a mapping key holds a step's environment.
fn is_env(key: &str) -> bool {
    key == "env" || key == "environment"
}

/// Whether `value` names `variable` anywhere but as a key of an `env:` mapping.
fn names_variable(value: &serde_json::Value, variable: &str) -> bool {
    match value {
        serde_json::Value::String(text) => text.contains(variable),
        serde_json::Value::Array(items) => items.iter().any(|item| names_variable(item, variable)),
        serde_json::Value::Object(map) => map.iter().any(|(key, item)| match item.as_object() {
            Some(env) if is_env(key) => env.values().any(|item| names_variable(item, variable)),
            _ => names_variable(item, variable),
        }),
        _ => false,
    }
}

/// The value the job's environment gives `variable` for one provider: the most specific group
/// that sets it, where its sources must agree. An unseen group may set it.
fn provider_value(groups: &[Group], variable: &str) -> Option<Option<String>> {
    for group in groups {
        let values: BTreeSet<Option<String>> = (group.layers.iter())
            .filter_map(|layer| Some(literal(layer.get(variable)?.as_deref())))
            .collect();
        match values.len() {
            0 if group.unseen => return Some(None),
            0 => {}
            1 => return values.into_iter().next(),
            _ => return Some(None),
        }
    }
    None
}

/// The value the job's environment gives `variable`. Providers that disagree give a value cigen
/// can't know.
fn job_value(providers: &[Vec<Group>], variable: &str) -> Option<Option<String>> {
    let values: BTreeSet<Option<Option<String>>> = (providers.iter())
        .map(|groups| provider_value(groups, variable))
        .collect();
    match values.len() {
        1 => values.into_iter().next().flatten(),
        _ => Some(None),
    }
}

/// `value` split on `separator`, empty pieces dropped.
fn split(value: &str, separator: &str) -> Vec<String> {
    (value.split(separator))
        .filter(|piece| !piece.is_empty())
        .map(str::to_string)
        .collect()
}

impl Walk<'_> {
    /// Reads where each compose variable may come from in a job: its environment for each
    /// provider (`providers`) and every step in `calls`.
    pub(in crate::inputs::steps) fn compose_env(
        &mut self,
        providers: &[Vec<Group>],
        calls: &[serde_json::Value],
    ) {
        self.compose = ComposeEnv(
            (VARIABLES.iter())
                .map(|variable| {
                    let found = Variable {
                        job: job_value(providers, variable),
                        step: None,
                        written: calls.iter().any(|call| names_variable(call, variable)),
                    };
                    (*variable, found)
                })
                .collect(),
        );
    }

    /// Sets the step's own values from its `env:` (or `environment:`), if it has one (a mapping
    /// without one inside a step leaves the step's), and returns what was there before.
    pub(in crate::inputs::steps) fn compose_step_env(
        &mut self,
        map: &serde_json::Map<String, serde_json::Value>,
    ) -> StepValues {
        let env = (map.iter()).find_map(|(key, value)| value.as_object().filter(|_| is_env(key)));
        let mut before = Vec::new();
        for (variable, found) in &mut self.compose.0 {
            before.push((*variable, found.step.clone()));
            if let Some(env) = env {
                found.step = env.get(*variable).map(|value| literal(value.as_str()));
            }
        }
        before
    }

    /// Restores the step's own values to `before`.
    pub(in crate::inputs::steps) fn compose_step_restore(&mut self, before: StepValues) {
        for (variable, step) in before {
            if let Some(found) = self.compose.0.get_mut(variable) {
                found.step = step;
            }
        }
    }

    /// The value `variable` has for the step (None when it's unset), or why cigen can't tell.
    fn compose_variable(&self, variable: &str) -> Result<Option<String>, String> {
        let found = self.compose.0.get(variable).cloned().unwrap_or_default();
        // The step's `env:` wins over a `$GITHUB_ENV` write, which wins over the job's.
        let unseen = found.written || self.outside_written.borrow().unknown_env;
        let set = match (found.step, unseen) {
            (Some(step), _) => Some(step),
            (None, true) => Some(None),
            (None, false) => found.job,
        };
        match set {
            Some(Some(value)) => Ok(Some(value)),
            Some(None) => Err(format!(
                "`{variable}`, which compose reads, set where cigen can't read its value"
            )),
            None => Ok(None),
        }
    }

    /// The compose files `COMPOSE_FILE` names for the step (none when it's unset), or why cigen
    /// can't tell.
    pub(super) fn compose_file_env(&self) -> Result<Vec<String>, String> {
        let Some(value) = self.compose_variable(FILE)? else {
            return Ok(Vec::new());
        };
        // Compose splits it on `COMPOSE_PATH_SEPARATOR`, else `:` (`;` on Windows, where a drive
        // holds a `:`).
        let separator = match self.compose_variable(SEPARATOR)? {
            Some(separator) => separator,
            None if value.contains(';') => ";".to_string(),
            None => ":".to_string(),
        };
        Ok(split(&value, &separator))
    }

    /// The env files compose reads for a command run from `dir` with its project in `project`:
    /// `.env` in each, and each of `named` (`--env-file`, else `COMPOSE_ENV_FILES`) from `dir`. Each
    /// one there is an input, and one that sets a compose variable makes the job always run.
    pub(super) fn compose_env_files(
        &mut self,
        root: &Path,
        dir: &str,
        project: &str,
        named: &[String],
    ) {
        // Without `--env-file`, compose reads `COMPOSE_ENV_FILES`, split on commas.
        let from_env;
        let named = match (named.is_empty(), self.compose_variable(ENV_FILES)) {
            (true, Ok(Some(value))) => {
                from_env = split(&value, ",");
                &from_env[..]
            }
            (true, Err(why)) => {
                self.unplaced.insert(why);
                named
            }
            _ => named,
        };
        let mut files: Vec<String> = [dir, project]
            .iter()
            .flat_map(|folder| resolve_each(folder, ".env"))
            .collect();
        files.extend(named.iter().flat_map(|file| resolve_each(dir, file)));
        files.dedup();
        for file in files {
            match crate::tree::read_to_string(root, Path::new(&file)) {
                Ok(Some(text)) => {
                    if let Some(variable) = VARIABLES.iter().find(|name| text.contains(*name)) {
                        self.unplaced.insert(format!(
                            "`{file}`, an env file that sets `{variable}`, which compose reads"
                        ));
                    }
                    // Placed as a mount's source is, from the root: a link out of the project
                    // can't be hashed.
                    self.mount_source(&file, &BTreeSet::from([String::new()]));
                }
                Ok(None) => {
                    // A named env file that isn't there fails compose; `.env` is optional.
                }
                Err(error) => {
                    self.unplaced.insert(format!("`{file}`: {error}"));
                }
            }
        }
    }
}
