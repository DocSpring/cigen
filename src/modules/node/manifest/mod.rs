//! Files the manifests point the install at: pnpm's `patchedDependencies`, Yarn's `patch:`
//! protocol, local dependencies (`file:`, `link:`, `portal:`, npm's bare `./` paths) and Yarn's
//! `exec:` scripts.
//!
//! The manifests the install reads are read strictly: `package.json` in `path` and each folder
//! above it, the workspace's members under `path` (`members.rs`), `pnpm-workspace.yaml` in `path`
//! and each folder above it, and each local package they point at. One that isn't valid, or that
//! points outside the project, fails generation. Every other tracked `package.json` under `path`
//! (a fixture, an example) is read leniently: what it points at in the project is hashed, and
//! nothing in it is an error.
//!
//! A `file:` tarball or directory is hashed whole: pnpm and Yarn copy it in, and npm links it.
//! What the install links (`link:`, `portal:`) is source, like a workspace package: its
//! `package.json` is hashed and followed, and the rest is the job's `inputs`. Remote specs
//! (versions, tags, `npm:` aliases, git and tarball URLs, `git+file:`, `workspace:`, `catalog:`)
//! are pinned by the lockfile, which is an input already.
//!
//! What a strict manifest points at that cigen can't hash (a file git doesn't track, a form it
//! can't read) is a problem: the module makes the job run every time, with a warning.
use super::custom::resolve;
use crate::modules::in_path;
use crate::modules::paths::{anchored, dirs_up};
use anyhow::{Context, Result};
use members::Members;
use serde_json::Value as Json;
use serde_yaml::Value as Yaml;
use spec::{Local, locals};
use std::collections::BTreeSet;
use std::path::Path;

mod members;
mod spec;

/// Sections of a `package.json` whose values are dependency specs.
const SPEC_SECTIONS: &[&str] = &[
    "dependencies",
    "devDependencies",
    "optionalDependencies",
    "peerDependencies",
    // Yarn's.
    "resolutions",
    // npm's, which nest.
    "overrides",
];

/// What the manifests point at.
#[derive(Debug, Default, PartialEq)]
pub struct Found {
    /// Input patterns, relative to the project root.
    pub patterns: Vec<String>,
    /// What the job depends on that cigen can't hash, each said in a sentence.
    pub problems: Vec<String>,
}

/// A manifest to read, and whether the install reads it (strict) or not (lenient).
type Queued = (String, bool);

pub fn manifest_inputs(root: &Path, path: &str) -> Result<Found> {
    let members = Members::find(root, path);
    let mut strict: Vec<Queued> = dirs_up(path)
        .iter()
        .map(|dir| (in_path(dir, "package.json"), true))
        .collect();
    let mut lenient: Vec<Queued> = Vec::new();
    for file in crate::pathspec::list_files(root, &in_path(path, "**/package.json"))? {
        let file = file.to_string_lossy().replace('\\', "/");
        if members.contains(folder(&file)) {
            strict.push((file, true));
        } else {
            lenient.push((file, false));
        }
    }
    let mut state = State {
        root,
        patterns: BTreeSet::new(),
        problems: BTreeSet::new(),
        queue: Vec::new(),
        read: BTreeSet::new(),
    };
    // Strict manifests first, so one also found as a fixture is read strictly.
    state.queue.extend(lenient.into_iter().rev());
    state.queue.extend(strict.into_iter().rev());
    for dir in dirs_up(path) {
        pnpm_workspace(&mut state, &dir)?;
    }
    while let Some((manifest, strict)) = state.queue.pop() {
        if state.read.insert(manifest.clone()) {
            package_json(&mut state, &manifest, strict)?;
        }
    }
    Ok(Found {
        patterns: state.patterns.into_iter().collect(),
        problems: state.problems.into_iter().collect(),
    })
}

struct State<'a> {
    root: &'a Path,
    patterns: BTreeSet<String>,
    problems: BTreeSet<String>,
    /// Manifests still to read; the last is next.
    queue: Vec<Queued>,
    read: BTreeSet<String>,
}

/// One manifest's references: its folder (its paths are relative to it), and whether it's
/// strict.
struct Refs<'a, 'b> {
    state: &'b mut State<'a>,
    dir: &'b str,
    manifest: &'b str,
    strict: bool,
}

impl Refs<'_, '_> {
    fn spec(&mut self, key: &str, spec: &str) -> Result<()> {
        match locals(spec) {
            Ok(found) => {
                for local in found {
                    self.local(key, local)?;
                }
            }
            Err(why) => self.problem(format!(
                "`{key}: {spec}` in `{}`, which cigen can't read ({why})",
                self.manifest
            )),
        }
        Ok(())
    }

    fn problem(&mut self, problem: String) {
        if self.strict {
            self.state.problems.insert(problem);
        }
    }

    /// `path` resolved from the manifest's folder, or `None` for a lenient manifest's path
    /// outside the project.
    fn resolve(&self, path: &str, key: &str) -> Result<Option<String>> {
        self.resolve_from(self.dir, path, key)
    }

    fn resolve_from(&self, base: &str, path: &str, key: &str) -> Result<Option<String>> {
        match resolve(base, path, key, self.manifest) {
            Ok(path) => Ok(Some(path)),
            Err(error) if self.strict => Err(error),
            Err(_) => Ok(None),
        }
    }

    fn local(&mut self, key: &str, local: Local) -> Result<()> {
        let candidates = match &local {
            Local::Copied(path) | Local::File(path) => {
                self.resolve(path, key)?.into_iter().collect()
            }
            Local::Linked(path) => match self.resolve(path, key)? {
                Some(dir) => {
                    self.follow(&dir);
                    vec![in_path(&dir, "package.json")]
                }
                None => Vec::new(),
            },
            // The project's root is where Yarn finds its lockfile, which may be any folder above
            // the manifest: each is hashed, erring towards running.
            Local::FromProjectRoot(path) => {
                let mut candidates = Vec::new();
                for dir in dirs_up(self.dir) {
                    candidates.extend(self.resolve_from(&dir, path, key)?);
                }
                candidates
            }
        };
        if let Local::Copied(_) = local
            && let Some(path) = candidates.first()
        {
            let path = path.clone();
            self.follow(&path);
        }
        let mut tracked = false;
        for path in &candidates {
            // The project root itself: everything in it.
            let pattern = if path == "." {
                "**".to_string()
            } else {
                anchored(".", path)
            };
            tracked |= !crate::pathspec::list_files(self.state.root, &pattern)?.is_empty();
            self.state.patterns.insert(pattern);
        }
        if !tracked && let Some(path) = candidates.first() {
            self.problem(format!(
                "`{path}`, which `{key}` in `{}` names, isn't a file git tracks, so cigen can't hash it",
                self.manifest
            ));
        }
        Ok(())
    }

    /// A local package's own manifest, read as strictly as the one that points at it.
    fn follow(&mut self, path: &str) {
        if self.state.root.join(path).is_dir() {
            self.state
                .queue
                .push((in_path(path, "package.json"), self.strict));
        }
    }

    /// Every spec in a nested object (npm's `overrides`, pnpm's catalogs).
    fn specs_in_json(&mut self, key: &str, value: &Json) -> Result<()> {
        match value {
            Json::String(spec) => self.spec(key, spec),
            Json::Object(entries) => {
                for (name, value) in entries {
                    self.specs_in_json(&format!("{key}.{name}"), value)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn specs_in_yaml(&mut self, key: &str, value: &Yaml) -> Result<()> {
        match value {
            Yaml::String(spec) => self.spec(key, spec),
            Yaml::Mapping(entries) => {
                for (name, value) in entries {
                    let name = name.as_str().unwrap_or_default();
                    self.specs_in_yaml(&format!("{key}.{name}"), value)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// `patchedDependencies`: package to patch file.
    fn patches(
        &mut self,
        key: &str,
        entries: impl Iterator<Item = (String, String)>,
    ) -> Result<()> {
        for (name, path) in entries {
            self.local(&format!("{key}.{name}"), Local::File(path))?;
        }
        Ok(())
    }
}

fn folder(file: &str) -> &str {
    file.rsplit_once('/').map_or(".", |(dir, _)| dir)
}

fn package_json(state: &mut State, manifest: &str, strict: bool) -> Result<()> {
    let Ok(text) = std::fs::read_to_string(state.root.join(manifest)) else {
        return Ok(());
    };
    let json: Json = match serde_json::from_str(&text) {
        Ok(json) => json,
        Err(error) if strict => {
            return Err(error).with_context(|| format!("`{manifest}` isn't valid JSON"));
        }
        // The install doesn't read it, and it's hashed as a `package.json` already.
        Err(_) => return Ok(()),
    };
    let mut refs = Refs {
        state,
        dir: folder(manifest),
        manifest,
        strict,
    };
    for section in SPEC_SECTIONS {
        if let Some(value) = json.get(section) {
            refs.specs_in_json(section, value)?;
        }
    }
    if let Some(pnpm) = json.get("pnpm") {
        if let Some(overrides) = pnpm.get("overrides") {
            refs.specs_in_json("pnpm.overrides", overrides)?;
        }
        if let Some(Json::Object(patched)) = pnpm.get("patchedDependencies") {
            let entries = patched
                .iter()
                .filter_map(|(name, path)| Some((name.clone(), path.as_str()?.to_string())));
            refs.patches("pnpm.patchedDependencies", entries)?;
        }
    }
    Ok(())
}

fn pnpm_workspace(state: &mut State, dir: &str) -> Result<()> {
    let config = in_path(dir, "pnpm-workspace.yaml");
    let Ok(text) = std::fs::read_to_string(state.root.join(&config)) else {
        return Ok(());
    };
    let yaml: Yaml = serde_yaml::from_str(&text)
        .map_err(|error| anyhow::anyhow!("`{config}` isn't valid YAML: {error}"))?;
    let mut refs = Refs {
        state,
        dir,
        manifest: &config,
        strict: true,
    };
    for key in ["overrides", "catalog", "catalogs"] {
        if let Some(value) = yaml.get(key) {
            refs.specs_in_yaml(key, value)?;
        }
    }
    if let Some(Yaml::Mapping(patched)) = yaml.get("patchedDependencies") {
        let entries = patched.iter().filter_map(|(name, path)| {
            Some((name.as_str()?.to_string(), path.as_str()?.to_string()))
        });
        refs.patches("patchedDependencies", entries)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
