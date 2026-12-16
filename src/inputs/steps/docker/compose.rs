//! Project files a compose command's services are given (#632): `docker compose run|up|create|
//! watch|build` (`docker-compose`, `podman compose`, `nerdctl compose`, `podman-compose`) starts
//! the services its compose file names, with the bind mounts, build contexts, env files, configs
//! and secrets that file names. cigen hashes the compose file (and the override file beside it,
//! which compose merges in), every project file those name, `run`'s own mounts, and the env files
//! that fill the compose file's variables (`.env`, `--env-file`), as `docker run`'s mounts are
//! (`mounts`). The job always runs when cigen can't tell which file compose reads (`-f` that isn't
//! a literal, `--project-directory`, `COMPOSE_FILE` set where cigen can't read its value), can't
//! find or parse it, or can't place a path it names (a variable, `extends`, `include`, a remote
//! build context). Named volumes and tmpfs hold nothing of the commit's. The images its services
//! pull, and those their builds' Dockerfiles pull, are looked up by digest (#808).

use super::super::Walk;
use super::mounts::Mount;
use super::runs::RunImage;
use crate::inputs::paths::resolve_each;
use command::{Compose, composes};
use serde_yaml::Value;
use std::collections::BTreeSet;
use std::path::Path;

mod command;
mod env;
mod services;
pub(in crate::inputs::steps) use env::ComposeEnv;

/// The base names compose looks for, in its order, and the override files it merges in.
const DEFAULTS: &[&str] = &[
    "compose.yaml",
    "compose.yml",
    "docker-compose.yaml",
    "docker-compose.yml",
];
const OVERRIDES: &[&str] = &[
    "compose.override.yaml",
    "compose.override.yml",
    "docker-compose.override.yaml",
    "docker-compose.override.yml",
];

/// The compose files compose reads from `dir` with no `-f`: the first default name it finds there
/// or in a folder above, with the override files beside it.
fn defaults(root: &Path, dir: &str) -> anyhow::Result<Vec<String>> {
    let mut at = Some(dir.to_string());
    while let Some(dir) = at {
        let join = |name: &str| match dir.as_str() {
            "" => name.to_string(),
            dir => format!("{dir}/{name}"),
        };
        for name in DEFAULTS {
            if crate::tree::is_file(root, Path::new(&join(name)))? {
                let mut found = vec![join(name)];
                for name in OVERRIDES {
                    if crate::tree::is_file(root, Path::new(&join(name)))? {
                        found.push(join(name));
                    }
                }
                return Ok(found);
            }
        }
        at = (!dir.is_empty()).then(|| {
            dir.rsplit_once('/')
                .map_or(String::new(), |(up, _)| up.to_string())
        });
    }
    Ok(Vec::new())
}

impl Walk<'_> {
    /// The compose files each compose command in the script's words reads, from each directory
    /// in `dirs` the script may be in, and every project file their services are given.
    pub(in crate::inputs::steps) fn docker_composes(
        &mut self,
        tokens: &[String],
        dirs: &BTreeSet<String>,
    ) {
        let Some(root) = self.root else {
            return;
        };
        let tokens = self.with_substitutions(tokens);
        for compose in composes(&tokens) {
            let (written, env_files, mounts) = match compose {
                Compose::Unreadable(why) => {
                    self.unplaced.insert(why);
                    continue;
                }
                Compose::Reads {
                    files,
                    env_files,
                    mounts,
                } => (files, env_files, mounts),
            };
            // `-f` wins over `COMPOSE_FILE`, which wins over the default names.
            let named = match written.is_empty() {
                true => match self.compose_file_env() {
                    Ok(named) => named,
                    Err(why) => {
                        self.unplaced.insert(why);
                        continue;
                    }
                },
                false => written,
            };
            let mut found = false;
            for dir in dirs {
                // From a folder where compose finds no file, it fails and starts nothing.
                let Some(files) = self.compose_files(root, dir, &named) else {
                    continue;
                };
                found = true;
                // Compose resolves relative paths from the project directory, the first file's.
                let project = files[0]
                    .rsplit_once('/')
                    .map_or("", |(dir, _)| dir)
                    .to_string();
                self.compose_env_files(root, dir, &project, &env_files);
                // Every file compose merges, read together for images: a `pull_policy` in an
                // override applies to the `image:` in the file before it.
                let mut documents = Vec::new();
                for file in &files {
                    documents.extend(self.compose_file(root, file, &project));
                }
                if documents.len() == files.len() {
                    self.compose_images(root, &documents, &project);
                }
                let from = BTreeSet::from([project.clone()]);
                for mount in &mounts {
                    match mount {
                        Mount::Source(source) => self.mount_source(source, &from),
                        Mount::Unreadable(why) => {
                            self.unplaced.insert(why.clone());
                        }
                    }
                }
            }
            if !found {
                let dirs: Vec<&str> = (dirs.iter())
                    .map(|dir| if dir.is_empty() { "." } else { dir.as_str() })
                    .collect();
                self.unplaced.insert(format!(
                    "a compose file cigen can't find from `{}`",
                    dirs.join("`, `")
                ));
            }
        }
    }

    /// The compose files compose reads from `dir`: those `named` (`-f` or `COMPOSE_FILE`), every
    /// one of which must be there, or the default names. None when it finds none.
    fn compose_files(&mut self, root: &Path, dir: &str, named: &[String]) -> Option<Vec<String>> {
        if named.is_empty() {
            return match defaults(root, dir) {
                Ok(files) => (!files.is_empty()).then_some(files),
                Err(error) => {
                    self.unplaced
                        .insert(format!("a compose file from `{dir}`: {error}"));
                    None
                }
            };
        }
        let files: Vec<String> = named
            .iter()
            .flat_map(|file| resolve_each(dir, file))
            .collect();
        let all_there = files.len() == named.len()
            && files
                .iter()
                .all(|file| crate::tree::is_file(root, Path::new(file)).unwrap_or(true));
        all_there.then_some(files)
    }

    /// Compose file `file`, and every project file it gives a service, from folder `project`.
    /// Gives the parsed file, or none when cigen can't follow it (the job then always runs).
    fn compose_file(&mut self, root: &Path, file: &str, project: &str) -> Option<Value> {
        let text = match crate::tree::read_to_string(root, Path::new(file)) {
            Ok(Some(text)) => text,
            Ok(None) => {
                self.unplaced
                    .insert(format!("`{file}`, a compose file cigen can't find"));
                return None;
            }
            Err(error) => {
                self.unplaced.insert(format!("`{file}`: {error}"));
                return None;
            }
        };
        let counted = self
            .submodule_holding(file)
            .unwrap_or_else(|| file.to_string());
        self.files.insert(counted);
        let document: Value = match serde_yaml::from_str(&text) {
            Ok(document) => document,
            Err(error) => {
                self.unplaced.insert(format!(
                    "`{file}`, a compose file cigen can't parse: {error}"
                ));
                return None;
            }
        };
        let sources = match services::sources(&document) {
            Ok(sources) => sources,
            Err(why) => {
                self.unplaced.insert(format!("`{file}`: {why}"));
                return None;
            }
        };
        // Compose reads a relative source from the project directory; an absolute or home one
        // is placed as `docker run`'s are.
        let from = BTreeSet::from([project.to_string()]);
        for source in sources {
            self.mount_source(&source, &from);
        }
        Some(document)
    }

    /// The images the services of a compose command's files (`documents`) pull, and those their
    /// builds' Dockerfiles pull, from folder `project`.
    fn compose_images(&mut self, root: &Path, documents: &[Value], project: &str) {
        let images = match services::images(documents) {
            Ok(images) => images,
            Err(why) => {
                self.unplaced.insert(format!("a compose file: {why}"));
                return;
            }
        };
        for image in images {
            match image {
                services::Image::Pulled(reference) => {
                    self.run_image(RunImage::Reference(reference))
                }
                services::Image::Built { dockerfile, args } => {
                    // A path with a variable is refused with the build's other paths.
                    if dockerfile.contains('$') {
                        continue;
                    }
                    for path in resolve_each(project, &dockerfile) {
                        self.dockerfile_images(root, &path, &args);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
