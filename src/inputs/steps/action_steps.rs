//! A local composite action's steps, read as the job's own (#722). Each step goes through the
//! same walk as a step in the job (`Walk::value`), so its `run:` meets the strict reader with its
//! own `shell` and `working-directory`, and a `uses:` of another local action is read in turn.
//! The action's steps start at the root: a job's `defaults` don't reach into an action.
//!
//! `${{ inputs.<name> }}` is the value the caller gives in `with:`, or else the input's
//! `default`, when that's a literal. Anything else stays an expression, a value cigen can't see.
//! `${{ runner.temp }}` reads as `${RUNNER_TEMP}`, which the runner sets to the same directory.
//! The action path (`$GITHUB_ACTION_PATH`, `${{ github.action_path }}`) is the action's directory
//! in the workspace, as the runner sets it, so it reads as the literal `./<dir>`. The action's
//! files are hashed, and which of them a step may reach is checked apart (`crate::inputs::named`),
//! so this reading only has to let the strict reader see the rest of the step. Each refusal names
//! the action's file and the step.

use super::{BASH_WITHOUT_ERREXIT, Starts, Walk};
use anyhow::Result;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// `${{ github.action_path }}`, in any case and spaced any way.
static ACTION_PATH_EXPRESSION: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\$\{\{\s*github\.action_path\s*\}\}").expect("a valid regex"));

/// `${{ runner.temp }}`, in any case and spaced any way: the runner's `$RUNNER_TEMP`.
static RUNNER_TEMP: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\$\{\{\s*runner\.temp\s*\}\}").expect("a valid regex"));

/// `$GITHUB_ACTION_PATH` or `${GITHUB_ACTION_PATH}`, and what follows it.
static ACTION_PATH_VARIABLE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"\$(\{GITHUB_ACTION_PATH\}|GITHUB_ACTION_PATH([^A-Za-z0-9_]|$))")
        .expect("a valid regex")
});

/// `${{ inputs.<name> }}`, spaced any way.
static INPUT: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\$\{\{\s*inputs\.([A-Za-z0-9_-]+)\s*\}\}").expect("a valid regex"));

impl Walk<'_> {
    /// Reads the steps of the composite action in `relative`, used by the step `map`.
    pub(super) fn action_steps(
        &mut self,
        root: &Path,
        relative: &str,
        map: &Map<String, Value>,
    ) -> Result<()> {
        let key = format!("./{relative}");
        // An action that uses itself, directly or not, is read once.
        if self.reading.contains(&key) {
            return Ok(());
        }
        // A JavaScript or Docker action, or one cigen can't read, may write anywhere outside
        // the project (STATUS 58).
        let Some((file, metadata)) = metadata(root, relative)? else {
            self.note_foreign();
            return Ok(());
        };
        let runs = &metadata["runs"];
        if runs["using"].as_str() != Some("composite") {
            self.note_foreign();
            return Ok(());
        }
        let steps = runs["steps"].as_array().cloned().unwrap_or_default();
        let inputs = literal_inputs(&metadata, map);
        let starts = Starts {
            start: String::new(),
            dirs: BTreeSet::from([String::new()]),
            shell: Some(BASH_WITHOUT_ERREXIT),
            outside: None,
        };
        self.reading.push(key);
        let depth = std::mem::replace(&mut self.depth, 0);
        let mut read = Ok(());
        for (index, step) in steps.iter().enumerate() {
            let mut step = filled(step, &inputs, relative);
            // An empty `working-directory` is the workspace, where a step runs anyway (an input
            // that defaults to `""`).
            if let Some(map) = step.as_object_mut()
                && map.get("working-directory").and_then(Value::as_str) == Some("")
            {
                map.remove("working-directory");
            }
            // A checkout with `submodules`, or a `git submodule` command, counts the pins (#721).
            // A step that isn't one cigen's schema reads isn't either of them.
            let parsed = serde_json::from_value::<crate::schema::Step>(step.clone());
            if parsed.is_ok_and(|step| crate::checkout_options::checks_out_submodules(&step)) {
                self.action_submodules = true;
            }
            let before = self.unplaced.clone();
            read = self.value(&step, &starts);
            let refused: Vec<String> = self.unplaced.difference(&before).cloned().collect();
            for why in refused {
                self.unplaced.remove(&why);
                // After the reason, which starts the entry for its hint and its kind
                // (`refusals::refused`).
                self.unplaced.insert(format!(
                    "{why}, in `{file}`, step {} ({})",
                    index + 1,
                    step_label(&step)
                ));
            }
            if read.is_err() {
                break;
            }
        }
        self.depth = depth;
        self.reading.pop();
        read
    }
}

/// The action's metadata file, as a project path, and what it holds.
fn metadata(root: &Path, relative: &str) -> Result<Option<(String, Value)>> {
    for name in ["action.yml", "action.yaml"] {
        let path = format!("{relative}/{name}");
        if let Some(text) = crate::tree::read_to_string(root, Path::new(&path))? {
            let yaml: serde_yaml::Value = serde_yaml::from_str(&text).unwrap_or_default();
            return Ok(Some((path, serde_json::to_value(yaml).unwrap_or_default())));
        }
    }
    Ok(None)
}

/// Each input the action's steps may read whose value cigen sees: the caller's literal in
/// `with:`, or else the input's literal `default`. An expression the caller gives that the step
/// would evaluate the same (`${{ matrix.node }}`, `${{ github.sha }}`) is put in as written, for
/// the walk to read in the job's context as it reads a job step's. One naming what differs inside
/// the action (`inputs`, `env`, `steps`, `job`) has no value here.
fn literal_inputs(metadata: &Value, map: &Map<String, Value>) -> BTreeMap<String, String> {
    let literal = |value: &Value| match value {
        Value::String(text) if !text.contains("${{") => Some(text.clone()),
        Value::String(text) if same_in_the_action(text) => Some(text.clone()),
        Value::Bool(_) | Value::Number(_) => Some(value.to_string()),
        _ => None,
    };
    let mut inputs = BTreeMap::new();
    for (name, input) in metadata["inputs"].as_object().into_iter().flatten() {
        if let Some(default) = input.get("default").and_then(literal) {
            inputs.insert(name.to_ascii_lowercase(), default);
        }
    }
    for (name, value) in map
        .get("with")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let name = name.to_ascii_lowercase();
        match literal(value) {
            Some(text) => inputs.insert(name, text),
            None => inputs.remove(&name),
        };
    }
    inputs
}

/// Whether every expression in `text` evaluates the same in the action as in the caller: none
/// names a context the action has its own of (`inputs`, `env`, `steps`, `job`) or a function.
fn same_in_the_action(text: &str) -> bool {
    text.split("${{").skip(1).all(|part| {
        let inside = part.split("}}").next().unwrap_or_default().trim();
        // The context the expression starts from: `matrix` in `matrix.environment`.
        let context = inside.split(['.', '[', ' ']).next().unwrap_or_default();
        !["inputs", "env", "steps", "job", "strategy"]
            .iter()
            .any(|own| context.eq_ignore_ascii_case(own))
            && !inside.contains('(')
    })
}

/// `step` with each `${{ inputs.<name> }}` whose value cigen sees put in, and the action path
/// as the action's directory `relative` in the workspace.
fn filled(step: &Value, inputs: &BTreeMap<String, String>, relative: &str) -> Value {
    match step {
        Value::String(text) => {
            let text = INPUT.replace_all(text, |found: &regex::Captures| {
                (inputs.get(&found[1].to_ascii_lowercase()).cloned())
                    .unwrap_or_else(|| found[0].to_string())
            });
            let dir = format!("./{relative}");
            let text = ACTION_PATH_EXPRESSION.replace_all(&text, |_: &regex::Captures| dir.clone());
            let text = ACTION_PATH_VARIABLE.replace_all(&text, |found: &regex::Captures| {
                let after = found.get(2).map_or("", |after| after.as_str());
                format!("{dir}{after}")
            });
            // The same directory the variable names, which the reader knows (#635).
            let text = RUNNER_TEMP.replace_all(&text, |_: &regex::Captures| "${RUNNER_TEMP}");
            Value::String(text.into_owned())
        }
        Value::Array(items) => Value::Array(
            (items.iter())
                .map(|item| filled(item, inputs, relative))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            (map.iter())
                .map(|(key, value)| (key.clone(), filled(value, inputs, relative)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// A step as a refusal names it: its `name`, its `uses`, or its `run`'s first line.
pub(in crate::inputs::steps) fn step_label(step: &Value) -> String {
    let text = |key: &str| step.get(key).and_then(Value::as_str);
    match (text("name"), text("uses"), text("run")) {
        (Some(name), _, _) => format!("`{name}`"),
        (_, Some(uses), _) => format!("`uses: {uses}`"),
        (_, _, Some(run)) => format!("`{}`", run.lines().next().unwrap_or_default()),
        _ => "a step".to_string(),
    }
}
