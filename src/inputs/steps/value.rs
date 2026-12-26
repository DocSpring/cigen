//! Reading a step's value: its strings, lists and mappings, with the keys that decide where its
//! script runs.

use super::shells::quoted;
use super::{BASH_WITHOUT_ERREXIT, Starts, Walk, sql_env};
use crate::inputs::paths::{Place, unquote};
use anyhow::Result;
use serde_json::Value;

impl Walk<'_> {
    /// Every file a string in `value` names, from where its step may be.
    pub(super) fn value(&mut self, value: &Value, starts: &Starts) -> Result<()> {
        match value {
            Value::String(text) => {
                if self.depth == 0 {
                    self.note_opaque_step(value);
                    self.foreign_step(value);
                }
                self.text(text, starts, false);
            }
            Value::Array(items) => {
                for item in items {
                    self.value(item, starts)?;
                }
            }
            Value::Object(map) => {
                if self.depth == 0 {
                    self.note_opaque_step(value);
                    self.foreign_step(value);
                }
                self.depth += 1;
                let read = self.object(map, starts);
                self.depth -= 1;
                read?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Every file the step (or the mapping in one) `map` names, from where it may be.
    fn object(&mut self, map: &serde_json::Map<String, Value>, starts: &Starts) -> Result<()> {
        self.local_action(map)?;
        self.action_installs_hooks(map);
        self.docker_action(map);
        self.restored(map);
        // A step's own working directory is relative to the workspace (on CircleCI, to
        // the job's working directory), so it starts from the root.
        let mut starts = starts.clone();
        let compose_before = self.compose_step_env(map);
        // The step's own mapping: its `env:` decides over the job's for its SQL (#980).
        if self.depth == 1 {
            self.step_sql_env = sql_env::of_step(&self.job_sql_env, map.get("env"));
            // What the step's `env:` or its script sets for every `make` it runs.
            let script = ["run", "command"]
                .iter()
                .filter_map(|key| map.get(*key).and_then(Value::as_str));
            self.step_make_env = (map.get("env")).is_some_and(|env| {
                super::env_files::sets_make_env(&serde_json::json!({"env": env}))
            }) || script
                .into_iter()
                .any(super::env_files::script_sets_make_env);
        }
        if let Some(Value::Object(env)) = map.get("env") {
            self.env_vars(
                env.iter()
                    .map(|(key, value)| (key.as_str(), value.as_str())),
            );
        }
        if let Some(Value::String(shell)) = map.get("shell") {
            starts.shell = self.shell(shell);
        }
        // Where the rest of the mapping is read from: one start per value a command's parameter
        // in its working directory may take (#695). Read from each, it counts what any names.
        let mut each = vec![starts];
        for key in ["working-directory", "working_directory"] {
            let Some(Value::String(own)) = map.get(key) else {
                continue;
            };
            let mut placed = Vec::new();
            let mut outside = None;
            for own in self.with_parameters(own) {
                match self.written_directory(&own, each[0].shell) {
                    None => {}
                    Some(Place::Inside(dir)) => placed.push(dir),
                    Some(Place::Unknown) => {
                        let shell = each[0].shell.unwrap_or(BASH_WITHOUT_ERREXIT);
                        let read = unquote(&own, shell.windows).unwrap_or(own.clone());
                        // An empty one is named, never shown as nothing (#729's review).
                        let shown = match read.trim() {
                            "" => "working-directory: \"\"".to_string(),
                            _ => self.rules.rooted(&read),
                        };
                        self.unplaced.insert(quoted(&shown));
                        if self.rules.leaves_project("", &read) {
                            outside = Some(quoted(&shown));
                        }
                    }
                }
            }
            if let Some(outside) = outside {
                for from in &mut each {
                    from.outside = Some(outside.clone());
                }
            }
            if placed.is_empty() {
                continue;
            }
            each = (each.iter())
                .flat_map(|from| {
                    placed.iter().map(move |dir| {
                        let mut from = from.clone();
                        from.dirs.insert(dir.clone());
                        from.start = dir.clone();
                        from.outside = None;
                        from
                    })
                })
                .collect();
        }
        for starts in &each {
            self.rest(map, starts)?;
        }
        self.compose_step_restore(compose_before);
        Ok(())
    }

    /// The text `own` with each value a command's parameter in it may take put in, or `own`
    /// itself when it holds none, or one cigen doesn't know (then left to be refused as written).
    fn with_parameters(&self, own: &str) -> Vec<String> {
        let rules = if self.rules.circleci() {
            crate::templates::Rules::CircleCi
        } else {
            crate::templates::Rules::GitHub
        };
        match super::parameters::instances(own, &self.parameters, rules) {
            super::parameters::Filled::Texts(texts) => texts,
            _ => vec![own.to_string()],
        }
    }

    /// The keys of the step (or mapping) `map` besides those that decide where it runs, read
    /// from `starts`.
    fn rest(&mut self, map: &serde_json::Map<String, Value>, starts: &Starts) -> Result<()> {
        let conditional = may_not_run(map);
        self.conditional += usize::from(conditional);
        let read = self.rest_keys(map, starts);
        self.conditional -= usize::from(conditional);
        read
    }

    fn rest_keys(&mut self, map: &serde_json::Map<String, Value>, starts: &Starts) -> Result<()> {
        self.dirs.insert(starts.start.clone());
        self.dirs.extend(starts.dirs.iter().cloned());
        // A step's name is a label, not a command, and its `trust_inputs` a reason.
        for (key, item) in map {
            match (key.as_str(), item) {
                ("name", _) => {}
                ("trust_inputs", _) if self.depth == 1 => {}
                // A script: only these run in the step's shell, where a move matters.
                ("run" | "command", Value::String(script)) => {
                    // On CircleCI, bash read `$BASH_ENV` before the first command (#918).
                    let shell = map.get("shell").and_then(Value::as_str);
                    let reread = if self.bash_env_read
                        && super::bash_env::bash(shell)
                        && self.bash_env_clean()
                    {
                        super::bash_env::without_reread(script)
                    } else {
                        None
                    };
                    let script = reread.as_deref().unwrap_or(script);
                    self.notes_bash_env_script(script);
                    self.text(script, starts, true);
                    self.notes_runner_env_file(&starts.start, &starts.dirs, script);
                }
                // `actions/github-script`'s `script` is JavaScript, not shell (#666).
                ("with", Value::Object(with)) if super::github_script::is_github_script(map) => {
                    self.github_script(with, starts)?;
                }
                _ => self.value(item, starts)?,
            }
        }
        Ok(())
    }
}

/// Whether the step (or a CircleCI step's body) `map` may not run, or may fail with the job going
/// on: an `if:`, `continue-on-error`, or a `when:` other than CircleCI's default `on_success`.
fn may_not_run(map: &serde_json::Map<String, Value>) -> bool {
    let set = |key: &str| map.get(key).is_some_and(|value| !value.is_null());
    set("if")
        || set("continue-on-error")
        || map
            .get("when")
            .is_some_and(|when| !when.is_null() && when.as_str() != Some("on_success"))
}
