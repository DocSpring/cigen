//! Reading what a job's commands run for the top-level default: each command by
//! [`super::commands::judge`], and the `package.json` scripts a package manager runs, command
//! by command in turn. A script cigen can't resolve or read leaves the job alone.

use super::Seen;
use super::commands::{Verdict, judge};
use crate::inputs::paths::{Rules, strict_programs};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Scripts a package manager runs unasked, on install: npm's whole install lifecycle (npm 11
/// runs `prepublish`, `preprepare` and `postprepare` on `npm ci` and `npm install` too, and
/// `dependencies` when the installed packages change), and pnpm's `pnpm:devPreinstall`.
const LIFECYCLE: &[&str] = &[
    "preinstall",
    "install",
    "postinstall",
    "prepublish",
    "preprepare",
    "prepare",
    "postprepare",
    "dependencies",
    "pnpm:devPreinstall",
];

/// Project files that make a package manager run project code of their own: pnpm's hooks file,
/// and settings that load a script into every run (npm's `node-options`, `script-shell` and
/// `onload-script`, Yarn's plugins). With one, the default leaves a job that runs one alone.
const MANAGER_HOOKS: &[(&str, &[&str])] = &[
    (".pnpmfile.cjs", &[]),
    (".pnpmfile.mjs", &[]),
    (".npmrc", &["node-options", "script-shell", "onload-script"]),
    (".yarnrc.yml", &["plugins", "yarnPath"]),
];

/// Cargo's settings files, whose `[alias]` can make one cargo subcommand run another (`fmt =
/// "test"`).
const CARGO_CONFIGS: &[&str] = &[".cargo/config.toml", ".cargo/config"];

/// Directories a search for `package.json` files doesn't enter.
const SKIPPED: &[&str] = &["node_modules", "target"];

pub(super) struct Check<'a> {
    seen: &'a Seen<'a>,
    /// The scripts being read or read already.
    visited: BTreeSet<String>,
    installs: bool,
}

impl<'a> Check<'a> {
    pub fn new(seen: &'a Seen<'a>) -> Self {
        Self {
            seen,
            visited: BTreeSet::new(),
            installs: false,
        }
    }

    /// Judges `command`; an error is why the job is left alone.
    pub fn command(&mut self, command: &[String]) -> Result<(), String> {
        if command.first().is_some_and(|program| program == "cargo")
            && let Some(file) = CARGO_CONFIGS.iter().find(|file| {
                std::fs::read_to_string(self.seen.root.join(file))
                    .is_ok_and(|text| text.contains("alias"))
            })
        {
            return Err(format!(
                "it runs `cargo`, and `{file}` may define an alias that makes a cargo subcommand run another"
            ));
        }
        self.verdict(judge(command), command)
    }

    /// The first of [`MANAGER_HOOKS`] the project has.
    fn manager_hook(&self) -> Option<&'static str> {
        MANAGER_HOOKS.iter().find_map(|(file, keys)| {
            let text = std::fs::read_to_string(self.seen.root.join(file)).ok()?;
            (keys.is_empty() || keys.iter().any(|key| text.contains(key))).then_some(*file)
        })
    }

    pub fn verdict(&mut self, verdict: Verdict, command: &[String]) -> Result<(), String> {
        if matches!(verdict, Verdict::Script(_) | Verdict::Install)
            && let Some(file) = self.manager_hook()
        {
            return Err(format!(
                "it runs a package manager, and `{file}` makes it run project code cigen doesn't read"
            ));
        }
        match verdict {
            Verdict::Fine => Ok(()),
            Verdict::Unknown(why) => Err(why),
            Verdict::RunsProject(family) => {
                let shown: Vec<&str> = command.iter().take(2).map(String::as_str).collect();
                Err(format!(
                    "it runs `{}`, which runs the project's own code (a build script, tests, a build backend) that may start a tool of a toolchain other than {family}",
                    shown.join(" ")
                ))
            }
            Verdict::Script(name) => self.script(&name),
            Verdict::Install => self.install(),
        }
    }

    /// Reads the root `package.json`'s script `name` and its `pre` and `post` hooks.
    fn script(&mut self, name: &str) -> Result<(), String> {
        if self.seen.moves {
            return Err(format!(
                "it runs the package script `{name}` after a `cd` or in a working directory, so cigen can't tell which `package.json` it is in"
            ));
        }
        if !self.visited.insert(name.to_string()) {
            return Ok(());
        }
        let scripts = scripts(&self.seen.root.join("package.json"))
            .ok_or("it runs a package script, and the root `package.json` can't be read")?;
        let Some(text) = scripts.get(name) else {
            return Err(format!(
                "it runs `{name}` through a package manager, which isn't a script in the root `package.json`"
            ));
        };
        for (name, text) in [
            (format!("pre{name}"), scripts.get(&format!("pre{name}"))),
            (name.to_string(), Some(text)),
            (format!("post{name}"), scripts.get(&format!("post{name}"))),
        ] {
            if let Some(text) = text {
                self.text(&format!("the `{name}` script of `package.json`"), text)?;
            }
        }
        Ok(())
    }

    /// Reads the install scripts of every `package.json` in the project: a workspace install
    /// runs each package's.
    fn install(&mut self) -> Result<(), String> {
        if std::mem::replace(&mut self.installs, true) {
            return Ok(());
        }
        let mut files = Vec::new();
        packages(self.seen.root, 0, &mut files);
        files.sort();
        for file in files {
            let Some(scripts) = scripts(&file) else {
                continue;
            };
            for name in LIFECYCLE {
                if let Some(text) = scripts.get(*name) {
                    let shown = file.strip_prefix(self.seen.root).unwrap_or(&file).display();
                    self.text(&format!("the `{name}` script of `{shown}`"), text)?;
                }
            }
        }
        Ok(())
    }

    /// Reads a script's text as a step's: every command of it must be known.
    fn text(&mut self, origin: &str, text: &str) -> Result<(), String> {
        let commands = strict_programs(text, false, &Rules::default())
            .ok_or_else(|| format!("{origin} is one cigen can't read"))?;
        if commands
            .iter()
            .any(|command| matches!(command[0].as_str(), "cd" | "pushd"))
        {
            return Err(format!("{origin} changes directory"));
        }
        for command in &commands {
            self.command(command)
                .map_err(|why| format!("in {origin}, {why}"))?;
        }
        Ok(())
    }
}

/// The `scripts` of the `package.json` at `path`; None when it can't be read. One without
/// scripts has none.
fn scripts(path: &Path) -> Option<BTreeMap<String, String>> {
    let text = std::fs::read_to_string(path).ok()?;
    let package: serde_json::Value = serde_json::from_str(&text).ok()?;
    let scripts = package
        .get("scripts")
        .and_then(|scripts| scripts.as_object());
    Some(
        scripts
            .into_iter()
            .flatten()
            .map(|(name, command)| (name.clone(), command.as_str().unwrap_or("\0").to_string()))
            .collect(),
    )
}

/// Every `package.json` under `directory`, to a depth no workspace layout exceeds.
fn packages(directory: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let path = entry.path();
        if path.is_dir() {
            if depth < 6 && !name.starts_with('.') && !SKIPPED.contains(&name.as_ref()) {
                packages(&path, depth + 1, found);
            }
        } else if name == "package.json" {
            found.push(path);
        }
    }
}
