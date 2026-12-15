//! Docker builds a job's steps run (#546): `docker build`, `docker buildx build`,
//! `docker image build` and `docker builder build` (or `podman`) in a script, and the
//! `docker/build-push-action` action. A build reads every file of its context and its
//! Dockerfile, so the job's inputs hash them all: a context of `.` is the whole project.
//!
//! `.dockerignore` isn't read: every file under the context counts, so a change to one the
//! build ignores still reruns the job. A build cigen can't read makes the job unhashable, so it
//! always runs: a context or Dockerfile it can't see (a variable, a URL, a path out of the
//! project), `docker buildx bake` (its contexts are in files cigen doesn't read), the action's
//! `build-contexts`, and options it can't tell apart from the context. A compose build's contexts
//! are read with its compose file (`compose.rs`).

use super::Walk;
use crate::inputs::paths::{UNREADABLE, resolve_dir_each, resolve_each};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::Path;

mod compose;
mod globals;
mod mounts;
mod parse;
mod routes;
mod runs;
mod substitutions;
mod tags;
pub(super) use compose::ComposeEnv;
pub(super) use parse::{Build, builds};
pub(super) use tags::Tags;

impl Walk<'_> {
    /// The context and Dockerfile of each Docker build in a script's shell words, from each
    /// directory in `dirs` the script may be in when it runs it.
    pub(super) fn docker_builds(&mut self, tokens: &[String], dirs: &BTreeSet<String>) {
        let tokens = self.with_substitutions(tokens);
        for build in builds(&tokens) {
            match build {
                Build::Unreadable(why) => {
                    self.unplaced.insert(why);
                }
                Build::Context { context, file, .. } => {
                    self.docker_context(&context, file.as_deref(), dirs, dirs)
                }
            }
        }
    }

    /// `uses: docker/build-push-action`: its `context` and `file`, from the workspace (an action
    /// doesn't run in a step's `working-directory`). With no `context` it builds the commit's
    /// whole tree (its Git context), as `.` does.
    pub(super) fn docker_action(&mut self, step: &Map<String, Value>) {
        self.docker_uses(step);
        let Some(Value::String(uses)) = step.get("uses") else {
            return;
        };
        if !crate::action_inputs::is_action(uses, "docker/build-push-action") {
            return;
        }
        let with = match crate::action_inputs::json_inputs(step.get("with")) {
            Ok(with) => with,
            Err(why) => {
                self.unplaced
                    .insert(format!("`docker/build-push-action`: {why}"));
                return;
            }
        };
        let input = |key: &str| with.get(key).copied();
        if input("build-contexts").is_some() {
            self.unplaced.insert(
                "`docker/build-push-action`'s `build-contexts`, which cigen doesn't follow"
                    .to_string(),
            );
            return;
        }
        let context = match input("context") {
            None => ".".to_string(),
            Some(Value::String(text)) => {
                let text = text.trim();
                match text.strip_prefix("{{defaultContext}}") {
                    Some("") => ".".to_string(),
                    Some(rest) => match rest.strip_prefix(':') {
                        Some(sub) => sub.to_string(),
                        None => text.to_string(),
                    },
                    None => text.to_string(),
                }
            }
            Some(other) => other.to_string(),
        };
        let file = match input("file") {
            None => None,
            Some(Value::String(text)) => Some(text.trim().to_string()),
            Some(other) => Some(other.to_string()),
        };
        // A Git context reads `file` inside it, a path context from the workspace: both count.
        let from_root = BTreeSet::from([String::new()]);
        let mut file_dirs = from_root.clone();
        file_dirs.extend(resolve_dir_each("", &context));
        self.docker_context(&context, file.as_deref(), &from_root, &file_dirs);
    }

    /// Every file under `context` and the Dockerfile `file`, each from any of its directories.
    fn docker_context(
        &mut self,
        context: &str,
        file: Option<&str>,
        dirs: &BTreeSet<String>,
        file_dirs: &BTreeSet<String>,
    ) {
        // `-` reads the context (or the Dockerfile) from standard input: what feeds it is the
        // script's own text, or a file it names.
        let mut contexts = Vec::new();
        if context != "-" {
            if unreadable(context) {
                self.unplaced.insert(format!(
                    "`{context}`, a Docker build context cigen can't read"
                ));
                return;
            }
            contexts = dirs
                .iter()
                .flat_map(|dir| resolve_dir_each(dir, context))
                .collect();
            if contexts.is_empty() {
                self.unplaced.insert(format!(
                    "`{context}`, a Docker build context out of the project"
                ));
                return;
            }
        }
        let mut files = Vec::new();
        if let Some(file) = file.filter(|file| *file != "-") {
            if unreadable(file) {
                self.unplaced
                    .insert(format!("`{file}`, a Dockerfile cigen can't read"));
                return;
            }
            files = file_dirs
                .iter()
                .flat_map(|dir| resolve_each(dir, file))
                .collect();
            if files.is_empty() {
                self.unplaced
                    .insert(format!("`{file}`, a Dockerfile out of the project"));
                return;
            }
        }
        let Some(root) = self.root else {
            return;
        };
        // A context that doesn't exist from one of the directories the step may be in has nothing
        // to hash there; one that exists from none of them is one cigen can't see (a Git context
        // docker reads as a URL, a directory an earlier step made), so the job always runs.
        let mut found = contexts.is_empty();
        for context in contexts {
            let listed = crate::tree::is_dir(root, Path::new(&context)).and_then(|is_dir| {
                found |= is_dir;
                if is_dir {
                    crate::tree::files_under(root, Path::new(&context))
                } else {
                    Ok(Vec::new())
                }
            });
            match listed {
                Ok(paths) => {
                    for path in paths {
                        let path = crate::pathspec::slash(&path);
                        let counted = self.submodule_holding(&path).unwrap_or(path);
                        self.files.insert(counted);
                    }
                }
                Err(error) => {
                    self.unplaced.insert(format!("`{context}`: {error}"));
                }
            }
        }
        if !found {
            self.unplaced.insert(format!(
                "`{context}`, a Docker build context that isn't in the project"
            ));
            return;
        }
        // BuildKit reads `<Dockerfile>.dockerignore` beside a Dockerfile in place of the
        // context's `.dockerignore` (one beside the context's own `Dockerfile` is in the context).
        let ignores: Vec<String> = files
            .iter()
            .map(|file| format!("{file}.dockerignore"))
            .collect();
        for file in files.into_iter().chain(ignores) {
            match crate::tree::is_file(root, Path::new(&file)) {
                Ok(true) => {
                    let counted = self.submodule_holding(&file).unwrap_or(file);
                    self.files.insert(counted);
                }
                Ok(false) => {}
                Err(error) => {
                    self.unplaced.insert(format!("`{file}`: {error}"));
                }
            }
        }
    }
}

/// Whether a context or Dockerfile is one cigen can't place: it expands, is a glob, a URL, a Git
/// remote (`git@…`, docker's `github.com/…`, a `#ref` fragment), starts from a home directory, or is where the script stopped being readable.
fn unreadable(word: &str) -> bool {
    word.is_empty()
        || word.starts_with(UNREADABLE)
        || word.starts_with('~')
        || word.starts_with("git@")
        || word.starts_with("github.com/")
        || word.contains("://")
        || word.contains(['$', '`', '*', '?', '[', '{', '#'])
}

#[cfg(test)]
mod tests;
