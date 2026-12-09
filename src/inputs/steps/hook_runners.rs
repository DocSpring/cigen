//! Git hook runners a step runs by name (#544): `pre-commit run` and `prek run` read
//! `.pre-commit-config.yaml`, `lefthook run` reads `lefthook.yml` and its scripts, and each runs
//! the hooks they name. No step names those files, so they count as the step's inputs, with the
//! project files the config names (a local hook's `entry: tools/lint.sh`).

use super::Walk;
use crate::inputs::paths::resolve;
use std::path::Path;

/// The configs a hook runner reads, by the program's name.
fn configs(program: &str) -> &'static [&'static str] {
    match program {
        "pre-commit" | "prek" | "pre_commit" => &[
            ".pre-commit-config.yaml",
            ".pre-commit-config.yml",
            "prek.toml",
        ],
        "lefthook" => &[
            "lefthook.yml",
            "lefthook.yaml",
            "lefthook.toml",
            "lefthook.json",
            ".lefthook.yml",
            ".lefthook.yaml",
            ".lefthook.toml",
            ".lefthook.json",
            "lefthook-local.yml",
            "lefthook-local.yaml",
            ".lefthook-local.yml",
            ".lefthook-local.yaml",
            ".config/lefthook.yml",
            ".config/lefthook.yaml",
        ],
        _ => &[],
    }
}

/// Directories of scripts a hook runner runs without naming them (lefthook's `scripts:`).
fn script_dirs(program: &str) -> &'static [&'static str] {
    match program {
        "lefthook" => &[".lefthook", ".lefthook-local"],
        _ => &[],
    }
}

impl Walk<'_> {
    /// Counts the configs, and the project files they name, of each hook runner `script` runs:
    /// any word that is one (`pre-commit`, `uvx pre-commit run`, `python -m pre_commit`).
    pub(super) fn hook_runner_configs(&mut self, script: &str) {
        let Some(root) = self.root else {
            return;
        };
        let words = script.split(|c: char| c.is_whitespace() || ";&|()\"'`".contains(c));
        let mut programs: Vec<&str> = words
            .map(|word| word.rsplit('/').next().unwrap_or(word))
            .filter(|word| !configs(word).is_empty())
            .collect();
        programs.sort_unstable();
        programs.dedup();
        for program in programs {
            for config in configs(program) {
                if let Ok(Some(text)) = crate::tree::read_to_string(root, Path::new(config)) {
                    self.files.insert(config.to_string());
                    self.named_by(root, &text);
                }
            }
            for dir in script_dirs(program) {
                for path in crate::tree::files_under(root, Path::new(dir)).unwrap_or_default() {
                    self.files.insert(crate::pathspec::slash(&path));
                }
            }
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
            if !path.starts_with("..")
                && crate::tree::is_file(root, Path::new(&path)).unwrap_or(false)
            {
                self.files.insert(path);
            }
        }
    }
}
