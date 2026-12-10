//! Git hook runners a step runs (#544): `pre-commit run` and `prek run` read
//! `.pre-commit-config.yaml`, `lefthook run` reads `lefthook.yml` and its scripts, and each runs
//! the hooks they name. No step names those files, so they count as the step's inputs, with the
//! project files the config names (a local hook's `entry: tools/lint.sh`).
//!
//! Only what cigen models is hashed: each runner's default configs at the project root, run
//! from the root, and the commands they run, read as a step's are (`commands.rs`). The runner
//! is found in each text the step may be (a matrix value, a command parameter, a conditional
//! expression's choice). Anything else makes the job always run: a config chosen by
//! `-c`/`--config` or `LEFTHOOK_CONFIG`, a start folder other than the root
//! (`working-directory`, or any move the step walk sees: a `cd` inside `if` or after `time`,
//! `env --chdir`; prek's `--cd`), prek's workspace mode (a nested config, or prek settings in
//! any `pyproject.toml` or `Cargo.toml`), lefthook's `extends`, `remotes`, `source_dir` and
//! `root` (in any syntax, or a config with an escape), `pre-commit/action`, `j178/prek-action`,
//! a local action that runs a runner, a runner named by a command parameter cigen can't fill,
//! and a runner a config's command runs.

mod commands;

use super::{Starts, Walk};
use crate::inputs::paths::{resolve, text_hook_runners};
use serde_json::{Map, Value};
use std::path::Path;

/// The configs a hook runner reads at the root, in its documented names.
fn configs(runner: &str) -> Vec<String> {
    match runner {
        "pre-commit" => vec![
            ".pre-commit-config.yaml".into(),
            ".pre-commit-config.yml".into(),
        ],
        "prek" => vec![
            ".pre-commit-config.yaml".into(),
            ".pre-commit-config.yml".into(),
            "prek.toml".into(),
        ],
        "lefthook" => {
            let mut names = Vec::new();
            for base in ["lefthook", "lefthook-local"] {
                for dir in ["", ".", ".config/"] {
                    for ext in ["yml", "yaml", "json", "jsonc", "toml"] {
                        names.push(format!("{dir}{base}.{ext}"));
                    }
                }
            }
            names
        }
        _ => Vec::new(),
    }
}

/// lefthook keys that reach files cigen doesn't model.
const LEFTHOOK_UNMODELLED: &[&str] = &[
    "extends",
    "remotes",
    "source_dir",
    "source_dir_local",
    "root",
];

/// Whether `text` (YAML, JSON or TOML, in any layout: one key a line, a flow or inline mapping,
/// JSON on one line, YAML's `? key`, a TOML table) may set one of `keys` at any level: a key
/// word followed by `:`, `=`, `]` or `.`, past quotes and blank space. A config with an escape
/// (`"ro\u006ft"`) may spell one cigen doesn't see, so it counts too.
fn sets_key(text: &str, keys: &[&str]) -> bool {
    if ["\\u", "\\U", "\\x"]
        .iter()
        .any(|escape| text.contains(escape))
    {
        return true;
    }
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    keys.iter().any(|key| {
        text.match_indices(key).any(|(at, _)| {
            let before = text[..at].chars().next_back();
            let rest = &text[at + key.len()..];
            !before.is_some_and(word)
                && !rest.starts_with(word)
                && rest
                    .trim_start_matches(|c: char| c == '"' || c == '\'' || c.is_whitespace())
                    .starts_with([':', '=', ']', '.'])
        })
    })
}

impl Walk<'_> {
    /// Counts the configs, and the project files they name, of each hook runner `script` runs
    /// from `start`, or makes the job always run where the runner may read what cigen doesn't
    /// model.
    /// `moved`: the walk saw the step change directory.
    pub(super) fn hook_runners(&mut self, script: &str, start: &str, moved: bool) {
        let Some(root) = self.root else {
            return;
        };
        if script.contains("LEFTHOOK_CONFIG") {
            self.unplaced
                .insert("`LEFTHOOK_CONFIG`, a lefthook config cigen doesn't read".into());
        }
        if script.contains("<<") && self.parameter_names_runner() {
            self.unplaced.insert(
                "a git hook runner named by a command parameter, whose config cigen doesn't read"
                    .into(),
            );
        }
        let runners = text_hook_runners(script);
        if self.in_hook_config && !runners.is_empty() {
            self.unplaced
                .insert("a git hook runner a hook runner's config runs".into());
            return;
        }
        for (runner, args) in runners {
            let moved = moved || !start.is_empty();
            if let Some(why) = self.hook_runner(root, runner, &args, moved) {
                self.unplaced
                    .insert(format!("`{runner}` {why}, which cigen doesn't read"));
            }
        }
    }

    /// Whether a value a command parameter takes runs a hook runner (`tool: prek`).
    fn parameter_names_runner(&self) -> bool {
        (self.parameters.values().flatten()).any(|value| !text_hook_runners(value).is_empty())
    }

    /// Counts `runner`'s configs, or says what about it cigen doesn't model.
    fn hook_runner(
        &mut self,
        root: &Path,
        runner: &str,
        args: &[String],
        moved: bool,
    ) -> Option<String> {
        let config = |word: &String| {
            ["-c", "--config", "-C", "--cd"].contains(&word.as_str())
                || word.starts_with("--config=")
                || word.starts_with("--cd=")
        };
        if args.iter().any(config) {
            return Some("with a config or folder of its own (`-c`, `--config`, `--cd`)".into());
        }
        if moved {
            return Some("run from a folder other than the project root, where it reads that folder's config".into());
        }
        if runner == "prek"
            && let Some(why) = self.prek_workspace(root)
        {
            return Some(why);
        }
        for name in configs(runner) {
            match crate::tree::read_to_string(root, Path::new(&name)) {
                Ok(None) => {}
                Ok(Some(text)) => {
                    if runner == "lefthook" && sets_key(&text, LEFTHOOK_UNMODELLED) {
                        return Some(format!(
                            "with `{name}` setting `extends`, `remotes`, `source_dir` or `root`"
                        ));
                    }
                    self.named_by(root, &text);
                    if let Some(why) = self.config_commands(runner, &name, &text) {
                        return Some(why);
                    }
                    self.files.insert(name);
                }
                Err(_) => return Some(format!("with `{name}`, a config cigen can't read")),
            }
        }
        if runner == "lefthook" {
            for dir in [".lefthook", ".lefthook-local"] {
                match crate::tree::files_under(root, Path::new(dir)) {
                    Ok(paths) => {
                        for path in paths {
                            self.files.insert(crate::pathspec::slash(&path));
                        }
                    }
                    Err(_) => return Some(format!("with `{dir}`, which cigen can't list")),
                }
            }
        }
        None
    }

    /// Reads each command config `name` runs as a step's, from the root, or says why it can't.
    fn config_commands(&mut self, runner: &str, name: &str, text: &str) -> Option<String> {
        let commands = match commands::commands(runner, name, text) {
            Ok(commands) => commands,
            Err(why) => return Some(format!("with `{name}`, {why}")),
        };
        let starts = Starts {
            start: String::new(),
            dirs: std::collections::BTreeSet::from([String::new()]),
            shell: None,
        };
        self.in_hook_config = true;
        for command in &commands {
            self.text(command, &starts, true);
        }
        self.in_hook_config = false;
        None
    }

    /// prek's workspace mode, which runs every nested config: one below the root, or prek
    /// settings in a `pyproject.toml` (`[tool.prek]`) or `Cargo.toml`
    /// (`[package.metadata.prek]`), at the root or below.
    fn prek_workspace(&self, root: &Path) -> Option<String> {
        let Ok(paths) = crate::tree::files_under(root, Path::new("")) else {
            return Some("in a project cigen can't list".into());
        };
        for path in paths.iter().map(|path| crate::pathspec::slash(path)) {
            let name = path.rsplit('/').next().unwrap_or_default();
            if path.contains('/') && configs("prek").iter().any(|config| config == name) {
                return Some(format!("in workspace mode, with `{path}`"));
            }
            if name != "pyproject.toml" && name != "Cargo.toml" {
                continue;
            }
            match crate::tree::read_to_string(root, Path::new(&path)) {
                Ok(Some(text)) if text.contains("prek") => {
                    return Some(format!("with prek settings in `{path}`"));
                }
                Ok(_) => {}
                Err(_) => return Some(format!("with `{path}`, which cigen can't read")),
            }
        }
        None
    }

    /// `uses: pre-commit/action` or `j178/prek-action`, which run a hook runner with options
    /// cigen doesn't read.
    pub(super) fn pre_commit_action(&mut self, step: &Map<String, Value>) {
        let Some(Value::String(uses)) = step.get("uses") else {
            return;
        };
        let action = uses
            .trim()
            .split('@')
            .next()
            .unwrap_or_default()
            .to_lowercase();
        let action = action.trim_end_matches('/');
        if ["pre-commit/action", "j178/prek-action"].contains(&action) {
            self.unplaced
                .insert(format!("`{action}`, whose hook runs cigen doesn't read"));
        }
    }

    /// A local action whose `run:` steps run a hook runner, from a folder cigen doesn't see.
    pub(super) fn action_hook_runners(&mut self, relative: &str, runs: &[String]) {
        if runs.iter().any(|run| !text_hook_runners(run).is_empty()) {
            self.unplaced.insert(format!(
                "a local action (`./{relative}`) that runs a git hook runner, whose config cigen \
                 doesn't read"
            ));
        }
    }

    /// Counts each project file `text` names from the root (`entry: tools/lint.sh`, `run:
    /// ./tools/lint.sh {staged_files}`).
    fn named_by(&mut self, root: &Path, text: &str) {
        let words = text.split(|c: char| c.is_whitespace() || "\"'`;&|()=,[]{}:".contains(c));
        for word in words.filter(|word| !word.is_empty() && !word.contains("://")) {
            let Some(path) = resolve("", word) else {
                continue;
            };
            if path.starts_with("..") {
                continue;
            }
            match crate::tree::is_file(root, Path::new(&path)) {
                Ok(true) => {
                    self.files.insert(path);
                }
                Ok(false) => {}
                Err(_) => {
                    self.unplaced.insert(format!(
                        "`{path}`, named by a git hook runner's config, which cigen can't read"
                    ));
                }
            }
        }
    }
}
