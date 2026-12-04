//! Walking a job's steps for the files they name, from every directory each step may start in
//! or move to, and for the directories cigen can't place.

use super::paths::{
    Place, cd_targets, default_working_directory, directory, project_path, resolve, words,
    workspace_relative,
};
use crate::schema::{CigenConfig, Job};
use anyhow::Result;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::Path;

pub(super) struct Walk<'a> {
    /// The project, where named files are looked up; None to look only for `unplaced`.
    root: Option<&'a Path>,
    /// Project files the steps name.
    pub files: BTreeSet<String>,
    /// Directories the steps name that cigen can't place, as written.
    pub unplaced: BTreeSet<String>,
}

impl<'a> Walk<'a> {
    pub fn new(root: Option<&'a Path>) -> Self {
        Self {
            root,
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
        let mut dirs = vec![String::new()];
        for block in [
            job.github.as_ref(),
            workflow.and_then(|workflow| workflow.github.as_ref()),
            config.github.as_ref(),
        ] {
            match default_working_directory(block) {
                Some(Place::Inside(dir)) => dirs.push(dir),
                Some(Place::Unknown) => {
                    self.unplaced
                        .insert("defaults.run.working-directory".to_string());
                }
                Some(Place::Outside) | None => {}
            }
        }
        self.value(&serde_json::to_value(&job.steps)?, &dirs)?;
        for name in commands {
            self.value(&serde_json::to_value(&config.commands[name].steps)?, &dirs)?;
        }
        Ok(())
    }

    /// Every file a string in `value` names, from any of `dirs` (project directories, `""` for
    /// the root) or a directory a step in it starts in or moves to.
    fn value(&mut self, value: &Value, dirs: &[String]) -> Result<()> {
        match value {
            Value::String(text) => self.text(text, dirs),
            Value::Array(items) => {
                for item in items {
                    self.value(item, dirs)?;
                }
            }
            Value::Object(map) => {
                self.local_action(map)?;
                // A step's own working directory, from wherever it could start.
                let mut dirs = dirs.to_vec();
                for key in ["working-directory", "working_directory"] {
                    if let Some(Value::String(own)) = map.get(key) {
                        let starts = dirs.clone();
                        for dir in &starts {
                            self.move_to(&mut dirs, dir, own);
                        }
                    }
                }
                for item in map.values() {
                    self.value(item, &dirs)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn text(&mut self, text: &str, dirs: &[String]) {
        let text = workspace_relative(text);
        // Each `cd` from every directory the script may be in by then: the ones it started in
        // and the ones earlier `cd`s reached (more than it really visits, never fewer).
        let mut starts = dirs.to_vec();
        for target in cd_targets(&text) {
            for index in 0..starts.len() {
                let from = starts[index].clone();
                self.move_to(&mut starts, &from, target);
            }
        }
        let Some(root) = self.root else {
            return;
        };
        for word in words(&text) {
            for dir in &starts {
                if let Some(relative) = resolve(dir, word)
                    && root.join(&relative).is_file()
                {
                    self.files.insert(relative);
                }
            }
        }
    }

    /// Adds where `target` leads from `from` to `dirs`, or notes it as unplaced.
    fn move_to(&mut self, dirs: &mut Vec<String>, from: &str, target: &str) {
        match directory(from, target) {
            Place::Inside(dir) => {
                if !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
            Place::Outside => {}
            Place::Unknown => {
                self.unplaced.insert(target.trim().to_string());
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
