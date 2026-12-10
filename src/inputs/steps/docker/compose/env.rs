//! What a compose command takes from its environment. `COMPOSE_FILE` names the compose files when
//! no `-f` does: cigen reads a literal value from the step's or the job's `env:` (the step's
//! first; an earlier step's `$GITHUB_ENV` write would win over the job's). Set anywhere else (such
//! a write, an env file, a value with a variable, or an environment cigen can't see), it's a file
//! cigen can't know, so the job always runs. The env files compose reads (`.env` from where it runs and from the project folder, and
//! each `--env-file`) fill the compose file's `${X}`, so each one there is an input; one that sets
//! `COMPOSE_FILE` itself makes the job always run.

use super::super::super::Walk;
use crate::inputs::paths::resolve_each;
use std::path::Path;

/// The variable that names the compose files.
const VARIABLE: &str = "COMPOSE_FILE";

/// Where `COMPOSE_FILE` comes from for the step being read.
#[derive(Debug, Clone, Default)]
pub(in crate::inputs::steps) struct ComposeEnv {
    /// The job's `env:` (the most specific block that sets it): its value, or None when cigen
    /// can't read it.
    job: Option<Option<String>>,
    /// The step's own `env:`, the same way.
    step: Option<Option<String>>,
    /// Whether any step's text (the job's own or a command's) names `COMPOSE_FILE`, as a write to
    /// `$GITHUB_ENV` would.
    written: bool,
}

/// `value` when cigen can read it as written: no variable, expression or substitution.
fn literal(value: Option<&str>) -> Option<String> {
    value
        .filter(|value| !value.is_empty() && !value.contains(['$', '`']))
        .map(str::to_string)
}

/// Whether `value` names `COMPOSE_FILE` anywhere but as a key of an `env:` mapping.
fn names_variable(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::String(text) => text.contains(VARIABLE),
        serde_json::Value::Array(items) => items.iter().any(names_variable),
        serde_json::Value::Object(map) => map.iter().any(|(key, item)| match key.as_str() {
            "env" => item
                .as_object()
                .is_some_and(|env| env.values().any(names_variable)),
            _ => names_variable(item),
        }),
        _ => false,
    }
}

impl Walk<'_> {
    /// Reads where `COMPOSE_FILE` may come from in `job`: its `env:` and its GitHub blocks'
    /// (`blocks`, most specific first), and every step in `calls`.
    pub(in crate::inputs::steps) fn compose_env(
        &mut self,
        env: &std::collections::BTreeMap<String, String>,
        blocks: &[Option<&serde_yaml::Mapping>],
        calls: &[serde_json::Value],
    ) {
        let from_blocks = blocks.iter().flatten().find_map(|block| {
            let value = block.get("env")?.get(VARIABLE)?;
            Some(literal(value.as_str()))
        });
        self.compose = ComposeEnv {
            job: env
                .get(VARIABLE)
                .map(|value| literal(Some(value)))
                .or(from_blocks),
            step: None,
            written: calls.iter().any(names_variable),
        };
    }

    /// Sets the step's own `COMPOSE_FILE` from its `env:`, if it has one (a mapping without
    /// `env:` inside a step leaves the step's), and returns what was there before.
    pub(in crate::inputs::steps) fn compose_step_env(
        &mut self,
        env: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Option<Option<String>> {
        let before = self.compose.step.clone();
        if let Some(env) = env {
            self.compose.step = env.get(VARIABLE).map(|value| literal(value.as_str()));
        }
        before
    }

    /// Restores the step's `COMPOSE_FILE` to `before`.
    pub(in crate::inputs::steps) fn compose_step_restore(
        &mut self,
        before: Option<Option<String>>,
    ) {
        self.compose.step = before;
    }

    /// The compose files `COMPOSE_FILE` names for the step (none when it's unset), or why cigen
    /// can't tell.
    pub(super) fn compose_file_env(&self) -> Result<Vec<String>, String> {
        let unknown = || {
            format!(
                "`{VARIABLE}`, which names the compose files, set where cigen can't read its value"
            )
        };
        // The step's `env:` wins over a `$GITHUB_ENV` write, which wins over the job's.
        let unseen = self.compose.written || self.outside_written.borrow().unknown_env;
        let set = match (&self.compose.step, unseen) {
            (Some(step), _) => Some(step.clone()),
            (None, true) => Some(None),
            (None, false) => self.compose.job.clone(),
        };
        match set {
            Some(Some(value)) => {
                // Compose splits it on `:` (`;` on Windows, where a drive holds a `:`).
                let separator = if value.contains(';') { ';' } else { ':' };
                Ok(value
                    .split(separator)
                    .filter(|file| !file.is_empty())
                    .map(str::to_string)
                    .collect())
            }
            Some(None) => Err(unknown()),
            None => Ok(Vec::new()),
        }
    }

    /// The env files compose reads for a command run from `dir` with its project in `project`:
    /// `.env` in each, and each of `named` (`--env-file`) from `dir`. Each one there is an input,
    /// and one that sets `COMPOSE_FILE` makes the job always run.
    pub(super) fn compose_env_files(
        &mut self,
        root: &Path,
        dir: &str,
        project: &str,
        named: &[String],
    ) {
        let mut files: Vec<String> = [dir, project]
            .iter()
            .flat_map(|folder| resolve_each(folder, ".env"))
            .collect();
        files.extend(named.iter().flat_map(|file| resolve_each(dir, file)));
        files.dedup();
        for file in files {
            match crate::tree::read_to_string(root, Path::new(&file)) {
                Ok(Some(text)) => {
                    if text.contains(VARIABLE) {
                        self.unplaced.insert(format!(
                            "`{file}`, an env file that sets `{VARIABLE}`, which names the compose files"
                        ));
                    }
                    // Placed as a mount's source is, from the root: a link out of the project
                    // can't be hashed.
                    self.mount_source(&file, &std::collections::BTreeSet::from([String::new()]));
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
