//! The values a step's literal `env:` gives variables, which a database client's SQL may hold
//! (#980): `psql -c "CREATE ROLE $PGUSER …"` is read with `PGUSER`'s value in, and `sql.rs`
//! checks the SQL that runs. Only a value nothing may have changed by then counts: a plain
//! literal from the most specific `env:`, on a GitHub-only config, before any step that may set
//! variables for later ones (an action, a script that names `$GITHUB_ENV` or `$BASH_ENV`, a
//! write to either), in a step whose text never sets the variable itself. Any other `$NAME` stays
//! a value cigen can't see.

use super::Walk;
use crate::schema::{CigenConfig, Job};
use serde_json::Value;
use std::collections::BTreeMap;

/// Each variable the job's `env:` blocks set, the most specific last: the top-level `github:`,
/// the workflow's, the job's `github:` and its own `env:`. Only on a config whose every provider
/// is GitHub, which resolves them so; on any other, and for a job whose `container:` sets an
/// `env:` of its own, none.
pub(super) fn of_job(config: &CigenConfig, job: &Job) -> BTreeMap<String, Option<String>> {
    let mut env = BTreeMap::new();
    let github_only = !config.providers.is_empty()
        && config.providers.iter().all(|provider| provider == "github");
    // The steps run in the container, with its `env:` too, combined in a way not to rely on.
    let container_env = (job.github.as_ref())
        .and_then(|block| block.get("container"))
        .is_some_and(|container| container.get("env").is_some());
    if !github_only || container_env {
        return env;
    }
    let workflow = (job.workflow.as_ref()).and_then(|name| config.workflows.get(name));
    let blocks = [
        config.github.as_ref(),
        workflow.and_then(|workflow| workflow.github.as_ref()),
        job.github.as_ref(),
    ];
    for block in blocks.into_iter().flatten() {
        match block.get("env") {
            None => {}
            Some(serde_yaml::Value::Mapping(vars)) => {
                for (name, value) in vars {
                    if let Some(name) = name.as_str() {
                        env.insert(name.to_string(), value.as_str().and_then(plain));
                    }
                }
            }
            // An expression that gives the whole mapping: any variable may be anything.
            Some(_) => return BTreeMap::new(),
        }
    }
    for (name, value) in &job.env {
        env.insert(name.clone(), plain(value));
    }
    env
}

/// `job` with the step's `env:` over it: a variable the step sets to anything but a plain
/// literal is unknown there, and an `env:` that isn't a mapping makes every one unknown.
pub(super) fn of_step(
    job: &BTreeMap<String, Option<String>>,
    env: Option<&Value>,
) -> BTreeMap<String, Option<String>> {
    let mut env_now = job.clone();
    match env {
        None => {}
        Some(Value::Object(vars)) => {
            for (name, value) in vars {
                env_now.insert(name.clone(), value.as_str().and_then(plain));
            }
        }
        Some(_) => env_now.clear(),
    }
    env_now
}

/// `value` when it's plain text: no expression, expansion, backtick, backslash or line break,
/// none of which GitHub or bash gives as written.
fn plain(value: &str) -> Option<String> {
    let odd = value.contains(['$', '`', '\\', '\n', '\r']) || value.contains("${{");
    (!odd).then(|| value.to_string())
}

/// Whether `text` names a file a line of which sets variables for later steps.
pub(super) fn names_env_files(text: &str) -> bool {
    text.contains("GITHUB_ENV") || text.contains("BASH_ENV")
}

/// Whether every mention of `name` in `text` is an expansion (`$NAME`, `${NAME}`): any other
/// (`NAME=x`, `export NAME`, `read NAME`, `unset NAME`) may set it in the step itself.
fn only_expanded(text: &str, name: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    (text.match_indices(name)).all(|(at, _)| {
        let before = &text[..at];
        let after = &text[at + name.len()..];
        let whole = !before.ends_with(word) && !after.starts_with(word);
        !whole || before.ends_with('$') || (before.ends_with("${") && after.starts_with('}'))
    })
}

impl Walk<'_> {
    /// The values `text`, a script of the step being read, may put into a database client's SQL:
    /// none after a step that may have set variables, and none the text may set itself.
    pub(super) fn sql_env_for(&self, text: &str) -> BTreeMap<String, String> {
        let carried = self.outside_written.borrow();
        if carried.opaque || carried.env_file || self.env_written {
            return BTreeMap::new();
        }
        (self.step_sql_env.iter())
            .filter_map(|(name, value)| Some((name.clone(), value.clone()?)))
            .filter(|(name, _)| only_expanded(text, name))
            .collect()
    }
}
