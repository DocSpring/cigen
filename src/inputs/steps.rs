//! Walking a job's steps for the files they name, from every directory each step may start in
//! or move to, and for the directories cigen can't place.
//!
//! Two passes over each script. The first follows its `cd`s in order from where the step
//! starts, as the shell would: a target it can't place (`$DIR`, a glob, a path that leaves the
//! project) makes the job unplaced, so it always runs. It reads only the config, so
//! `crate::skip_flow` gets the same answer as the hash. The second looks files up from every
//! directory the script could be in, over-including on purpose: each `cd` from every directory
//! reached so far, keeping only directories that exist, so it stays small.

use super::paths::{
    Place, ROOT, Rules, cd_targets, default_working_directory, project_path, resolve, shell_tokens,
    unquote, words,
};
use crate::schema::{CigenConfig, Job};
use anyhow::Result;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::Path;

/// More `cd`s than this in one step and cigen stops following them: the job always runs.
const MAX_CDS: usize = 64;

pub(super) struct Walk<'a> {
    /// The project, where named files are looked up; None to look only for `unplaced`.
    root: Option<&'a Path>,
    rules: Rules,
    /// Project files the steps name.
    pub files: BTreeSet<String>,
    /// What the steps name that cigen can't place, as written.
    pub unplaced: BTreeSet<String>,
}

/// Where a step's script may be: `start`, where it starts (None outside the project), and
/// `dirs`, every directory it might start in.
#[derive(Clone)]
struct Starts {
    start: Option<String>,
    dirs: BTreeSet<String>,
}

impl<'a> Walk<'a> {
    pub fn new(root: Option<&'a Path>) -> Self {
        Self {
            root,
            rules: Rules::default(),
            files: BTreeSet::new(),
            unplaced: BTreeSet::new(),
        }
    }

    /// The job's steps and those of the `commands` it uses, each starting at the root or a
    /// default working directory (the job's, its workflow's or the top-level `github:` block's).
    pub fn job(
        &mut self,
        config: &CigenConfig,
        job: &Job,
        commands: &BTreeSet<String>,
    ) -> Result<()> {
        let workflow = job
            .workflow
            .as_ref()
            .and_then(|name| config.workflows.get(name));
        if config
            .providers
            .iter()
            .any(|provider| provider == "circleci")
        {
            let working_directory = [job.circleci.as_ref(), config.circleci.as_ref()]
                .into_iter()
                .flatten()
                .find_map(|block| block.get("working_directory")?.as_str())
                .unwrap_or("~/project");
            self.rules = Rules::new(Some(working_directory));
        }
        let mut starts = Starts {
            start: Some(String::new()),
            dirs: BTreeSet::from([String::new()]),
        };
        let mut most_specific = None;
        for block in [
            job.github.as_ref(),
            workflow.and_then(|workflow| workflow.github.as_ref()),
            config.github.as_ref(),
        ] {
            let Some(place) = default_working_directory(block, &self.rules) else {
                continue;
            };
            if let Place::Inside(dir) = &place {
                starts.dirs.insert(dir.clone());
            }
            if place == Place::Unknown {
                self.unplaced
                    .insert("defaults.run.working-directory".to_string());
            }
            most_specific.get_or_insert(place);
        }
        match most_specific {
            Some(Place::Inside(dir)) => starts.start = Some(dir),
            Some(Place::Outside) => starts.start = None,
            Some(Place::Unknown) | None => {}
        }
        self.value(&serde_json::to_value(&job.steps)?, &starts)?;
        for name in commands {
            self.value(
                &serde_json::to_value(&config.commands[name].steps)?,
                &starts,
            )?;
        }
        Ok(())
    }

    /// Every file a string in `value` names, from where its step may be.
    fn value(&mut self, value: &Value, starts: &Starts) -> Result<()> {
        match value {
            Value::String(text) => self.text(text, starts),
            Value::Array(items) => {
                for item in items {
                    self.value(item, starts)?;
                }
            }
            Value::Object(map) => {
                self.local_action(map)?;
                // A step's own working directory is relative to the workspace (on CircleCI, to
                // the job's working directory), so it starts from the root.
                let mut starts = starts.clone();
                for key in ["working-directory", "working_directory"] {
                    let Some(Value::String(own)) = map.get(key) else {
                        continue;
                    };
                    let own = self.rules.rooted(&unquote(own));
                    match self.rules.directory("", &own) {
                        Place::Inside(dir) => {
                            starts.dirs.insert(dir.clone());
                            starts.start = Some(dir);
                        }
                        Place::Outside => starts.start = None,
                        Place::Unknown => {
                            self.unplaced.insert(own.replace(ROOT, "<workspace>"));
                        }
                    }
                }
                for item in map.values() {
                    self.value(item, &starts)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn text(&mut self, text: &str, starts: &Starts) {
        let tokens: Vec<String> = shell_tokens(text)
            .iter()
            .map(|token| self.rules.rooted(token))
            .collect();
        let targets = cd_targets(&tokens);
        if targets.len() > MAX_CDS {
            self.unplaced
                .insert(format!("{} `cd`s in one step", targets.len()));
            return;
        }
        self.follow(&targets, starts.start.clone());
        let Some(root) = self.root else {
            return;
        };
        // Every directory the script might be in, existing ones only.
        let mut dirs = starts.dirs.clone();
        if let Some(start) = &starts.start {
            dirs.insert(start.clone());
        }
        for target in &targets {
            let reached: Vec<String> = dirs
                .iter()
                .filter_map(|from| match self.rules.directory(from, target) {
                    Place::Inside(dir) if !dirs.contains(&dir) && root.join(&dir).is_dir() => {
                        Some(dir)
                    }
                    _ => None,
                })
                .collect();
            dirs.extend(reached);
        }
        let raw = words(text);
        let shell = tokens.iter().flat_map(|token| words(token));
        let named: BTreeSet<&str> = raw.chain(shell).collect();
        for word in named {
            for dir in &dirs {
                if let Some(relative) = resolve(dir, word)
                    && root.join(&relative).is_file()
                {
                    self.files.insert(relative);
                }
            }
        }
    }

    /// Follows `targets` in order from `start`, as the shell would, noting each one cigen can't
    /// place.
    fn follow(&mut self, targets: &[String], start: Option<String>) {
        let mut at = start;
        for target in targets {
            let place = match &at {
                Some(dir) => self.rules.directory(dir, target),
                // Outside the project, only a path from the workspace comes back in.
                None if target.starts_with(ROOT) => self.rules.directory("", target),
                None => match self.rules.directory("", target) {
                    Place::Unknown if !is_relative(target) => Place::Unknown,
                    _ => Place::Outside,
                },
            };
            match place {
                Place::Inside(dir) => at = Some(dir),
                Place::Outside => at = None,
                Place::Unknown => {
                    self.unplaced.insert(target.replace(ROOT, "<workspace>"));
                }
            }
        }
    }

    /// `uses: ./path/to/action` depends on every file in the action's directory.
    fn local_action(&mut self, map: &Map<String, Value>) -> Result<()> {
        let Some(root) = self.root else {
            return Ok(());
        };
        let Some(Value::String(uses)) = map.get("uses") else {
            return Ok(());
        };
        let Some(relative) = uses.strip_prefix("./").and_then(project_path) else {
            return Ok(());
        };
        let dir = root.join(&relative);
        if !dir.is_dir() {
            return Ok(());
        }
        for entry in walkdir::WalkDir::new(&dir).sort_by_file_name() {
            let entry = entry?;
            if entry.file_type().is_file() {
                let path = entry.path().strip_prefix(root)?;
                self.files.insert(path.to_string_lossy().replace('\\', "/"));
            }
        }
        Ok(())
    }
}

/// A plain relative path, with nothing cigen would need to expand.
fn is_relative(target: &str) -> bool {
    !target.contains(['$', '`', '~', '*', '?', '[', '{']) && !target.starts_with('/')
}
