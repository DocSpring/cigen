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
//! A local package in a folder git doesn't track, such as another member's build output
//! (`"@x/api": "../api/dist"`), is built by the job from that member's sources: it's hashed as
//! the tracked files of the nearest workspace member that holds it (#1089).
//!
//! What a strict manifest points at that cigen can't hash (a file git doesn't track, a form it
//! can't read) is a problem: the module makes the job run every time, with a warning.
use crate::modules::in_path;
use crate::modules::paths::dirs_up;
use anyhow::{Context, Result};
use members::Members;
use refs::Refs;
use serde_json::Value as Json;
use serde_yaml::Value as Yaml;
use std::collections::BTreeSet;
use std::path::Path;

mod links;
mod members;
mod refs;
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
    let members = Members::find(root, path)?;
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
    // Every manifest a sparse checkout left out, read (and fetched) in one batch.
    let paths: Vec<std::path::PathBuf> = strict
        .iter()
        .chain(&lenient)
        .map(|(file, _)| std::path::PathBuf::from(file))
        .collect();
    crate::tree::prefetch(root, &paths)?;
    let mut state = State {
        root,
        members,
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

pub(super) struct State<'a> {
    root: &'a Path,
    /// The workspaces' members: a local dependency on a folder git doesn't track, inside one of
    /// them, is hashed as that package's tracked files (`refs::Refs::enclosing_member`).
    members: Members,
    patterns: BTreeSet<String>,
    problems: BTreeSet<String>,
    /// Manifests still to read; the last is next.
    queue: Vec<Queued>,
    read: BTreeSet<String>,
}

fn folder(file: &str) -> &str {
    file.rsplit_once('/').map_or(".", |(dir, _)| dir)
}

fn package_json(state: &mut State, manifest: &str, strict: bool) -> Result<()> {
    let Some(text) = crate::tree::read_to_string(state.root, std::path::Path::new(manifest))?
    else {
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
    let Some(text) = crate::tree::read_to_string(state.root, std::path::Path::new(&config))? else {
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
