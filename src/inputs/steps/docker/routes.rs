//! Routes into a container other than a step's own `docker run` (#636): a job's GitHub
//! `container:` and its services (`volumes`, and `-v` or `--mount` in `options`), the top-level
//! services a job names, a `docker://` action's `args` and `entrypoint` naming the workspace as
//! the container sees it (`/github/workspace`), and `docker cp` of a project path into a
//! container. Each source is placed as a `docker run` mount's is (`Walk::mount_source`), from
//! the root: a project folder's files become inputs, and one cigen can't place makes the job
//! always run.

use super::super::Walk;
use super::mounts::{Mount, mounts};
use crate::inputs::paths::{ROOT, shell_tokens};
use crate::schema::{CigenConfig, Job};
use serde_yaml::Value;
use std::collections::BTreeSet;

/// Where a Docker action's container sees the workspace.
const ACTION_WORKSPACE: &str = "/github/workspace";

impl Walk<'_> {
    /// The project files a job's container and its services are given.
    pub(in crate::inputs::steps) fn job_containers(&mut self, config: &CigenConfig, job: &Job) {
        let mut containers: Vec<&Value> = Vec::new();
        if let Some(github) = &job.github {
            containers.extend(github.get("container"));
            if let Some(Value::Mapping(services)) = github.get("services") {
                containers.extend(services.values());
            }
        }
        for name in &job.services {
            if let Some(definition) = config.services.get(name.as_str()) {
                containers.push(definition);
                containers.extend(definition.get("github"));
            }
        }
        for container in containers {
            self.container_mounts(container);
        }
    }

    /// One container's (or service's) `volumes` and the mounts in its `options`.
    fn container_mounts(&mut self, container: &Value) {
        let mut words: Vec<String> = vec!["docker".into(), "run".into()];
        match container.get("volumes") {
            None => {}
            Some(Value::Sequence(volumes)) => {
                for volume in volumes {
                    match volume.as_str() {
                        Some(spec) => words.extend(["-v".to_string(), spec.to_string()]),
                        None => {
                            self.unplaced
                                .insert("a container's `volumes` entry cigen can't read".into());
                        }
                    }
                }
            }
            Some(_) => {
                self.unplaced
                    .insert("a container's `volumes`, which isn't a list".to_string());
            }
        }
        match container.get("options") {
            None => {}
            Some(Value::String(options)) => words.extend(shell_tokens(options, false)),
            Some(_) => {
                self.unplaced
                    .insert("a container's `options`, which isn't text".to_string());
            }
        }
        // The image ends the options, as on a command line.
        words.push("image".to_string());
        self.read_mounts_from_root(&words);
    }

    /// The mounts in `words`, each placed from the root.
    fn read_mounts_from_root(&mut self, words: &[String]) {
        let root = BTreeSet::from([String::new()]);
        for found in mounts(words) {
            match found {
                Mount::Unreadable(why) => {
                    self.unplaced.insert(why);
                }
                Mount::Source(source) => self.mount_source(&source, &root),
            }
        }
    }

    /// A `docker://` action's `args` and `entrypoint`: each word naming `/github/workspace` is
    /// that project path.
    pub(in crate::inputs::steps) fn docker_uses(
        &mut self,
        step: &serde_json::Map<String, serde_json::Value>,
    ) {
        let Some(serde_json::Value::String(uses)) = step.get("uses") else {
            return;
        };
        if !uses.trim().starts_with("docker://") {
            return;
        }
        // Inputs in any case, as GitHub matches them (#668).
        let with = match crate::action_inputs::json_inputs(step.get("with")) {
            Ok(with) => with,
            Err(why) => {
                self.unplaced.insert(format!("`{}`: {why}", uses.trim()));
                return;
            }
        };
        let root = BTreeSet::from([String::new()]);
        for key in ["args", "entrypoint"] {
            let Some(value) = with.get(key).copied() else {
                continue;
            };
            let text = match value {
                serde_json::Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            for word in shell_tokens(&text, false) {
                let Some(at) = word.find(ACTION_WORKSPACE) else {
                    continue;
                };
                let rest = &word[at + ACTION_WORKSPACE.len()..];
                if rest.is_empty() || rest.starts_with('/') {
                    self.mount_source(&format!("{ROOT}{rest}"), &root);
                }
            }
        }
    }
}

/// The project path `docker cp` copies into a container: `docker [container] cp [options]
/// SOURCE CONTAINER:PATH`, from the subcommand on; `-` is standard input, the file `stdin`. None when it copies out (the source names a container) or isn't a
/// copy.
pub(super) fn copied_in(args: &[&str], stdin: Option<&str>) -> Option<Mount> {
    let args = match args {
        ["cp", rest @ ..] | ["container", "cp", rest @ ..] => rest,
        _ => return None,
    };
    let paths: Vec<&str> = args
        .iter()
        .copied()
        .filter(|arg| !arg.starts_with('-') || *arg == "-")
        .collect();
    let [source, target] = paths.as_slice() else {
        return Some(Mount::Unreadable(format!(
            "`docker cp {}`, a copy cigen can't read",
            args.join(" ")
        )));
    };
    if *source == "-" {
        // A tar archive on standard input: the file it's redirected from, or anything.
        return Some(match stdin {
            Some(file) => Mount::Source(file.to_string()),
            None => {
                Mount::Unreadable("`docker cp -`, which copies in whatever it's given".to_string())
            }
        });
    }
    // A container's path is `name:path`; a drive's colon (`D:\a`) is part of a host path.
    let names_container = |path: &str| {
        path.split_once(':')
            .is_some_and(|(name, _)| name.len() > 1 && !name.contains(['/', '\\']))
    };
    (names_container(target) && !names_container(source))
        .then(|| Mount::Source((*source).to_string()))
}
