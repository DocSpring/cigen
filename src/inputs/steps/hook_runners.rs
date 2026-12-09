//! Git hook runners a step runs (#544): `pre-commit run` and `prek run` read
//! `.pre-commit-config.yaml`, `lefthook run` reads `lefthook.yml` and its scripts, and each runs
//! the hooks they name. No step names those files, so they count as the step's inputs, with the
//! project files the config names (a local hook's `entry: tools/lint.sh`).
//!
//! Only what cigen models is hashed: each runner's default configs at the project root, run
//! from the root. Anything else makes the job always run: a config chosen by `-c`/`--config` or
//! `LEFTHOOK_CONFIG`, a start folder other than the root (`working-directory`, `cd`, prek's
//! `--cd`), prek's workspace mode (a nested config, `[tool.prek]` in `pyproject.toml`),
//! lefthook's `extends`, `remotes`, `source_dir` and `root`, `pre-commit/action`, a local
//! action that runs a runner, and a runner named by a command parameter.

use super::Walk;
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

/// Whether `text` (YAML, JSON or TOML) sets one of `keys` at any level.
fn sets_key(text: &str, keys: &[&str]) -> bool {
    text.lines().any(|line| {
        let line = line
            .trim_start()
            .trim_start_matches("- ")
            .trim_start_matches(['"', '\'']);
        keys.iter().any(|key| {
            line.strip_prefix(key).is_some_and(|rest| {
                let rest = rest.trim_start_matches(['"', '\'']).trim_start();
                rest.starts_with(':') || rest.starts_with('=')
            })
        })
    })
}

impl Walk<'_> {
    /// Counts the configs, and the project files they name, of each hook runner `script` runs
    /// from `start`, or makes the job always run where the runner may read what cigen doesn't
    /// model.
    pub(super) fn hook_runners(&mut self, script: &str, start: &str) {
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
        for (runner, args) in text_hook_runners(script) {
            if let Some(why) = self.hook_runner(root, runner, &args, script, start) {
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
        script: &str,
        start: &str,
    ) -> Option<String> {
        let config = |word: &String| {
            ["-c", "--config", "-C", "--cd"].contains(&word.as_str())
                || word.starts_with("--config=")
                || word.starts_with("--cd=")
        };
        if args.iter().any(config) {
            return Some("with a config or folder of its own (`-c`, `--config`, `--cd`)".into());
        }
        let moves = script.split(['\n', ';', '&', '|', '(']).any(|command| {
            let first = command.split_whitespace().next().unwrap_or_default();
            matches!(first, "cd" | "pushd")
        });
        if !start.is_empty() || moves {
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
                    self.files.insert(name);
                    self.named_by(root, &text);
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

    /// prek's workspace mode, which runs every nested config: one below the root, or
    /// `[tool.prek]` in `pyproject.toml`.
    fn prek_workspace(&self, root: &Path) -> Option<String> {
        let pyproject = crate::tree::read_to_string(root, Path::new("pyproject.toml"));
        if !matches!(&pyproject, Ok(None) | Ok(Some(_))) {
            return Some("with a `pyproject.toml` cigen can't read".into());
        }
        if let Ok(Some(text)) = pyproject
            && text.contains("[tool.prek")
        {
            return Some("with `[tool.prek]` in `pyproject.toml`".into());
        }
        let Ok(paths) = crate::tree::files_under(root, Path::new("")) else {
            return Some("in a project cigen can't list".into());
        };
        let nested = paths
            .iter()
            .map(|path| crate::pathspec::slash(path))
            .find(|path| {
                path.contains('/')
                    && path
                        .rsplit('/')
                        .next()
                        .is_some_and(|name| configs("prek").iter().any(|c| c == name))
            });
        nested.map(|path| format!("in workspace mode, with `{path}`"))
    }

    /// `uses: pre-commit/action`, which runs pre-commit with options cigen doesn't read.
    pub(super) fn pre_commit_action(&mut self, step: &Map<String, Value>) {
        let Some(Value::String(uses)) = step.get("uses") else {
            return;
        };
        if uses.trim().split('@').next() == Some("pre-commit/action") {
            self.unplaced
                .insert("`pre-commit/action`, whose hook runs cigen doesn't read".into());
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
