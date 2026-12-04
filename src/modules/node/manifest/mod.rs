//! Files the manifests point the install at: pnpm's `patchedDependencies`, Yarn's `patch:`
//! protocol, local dependencies (`file:`, `link:`, `portal:`, npm's bare `./` paths) and Yarn's
//! `exec:` scripts. They're read from every manifest the install uses: `package.json` in `path`
//! and each folder above it, every tracked `package.json` under `path`, and `pnpm-workspace.yaml`
//! in `path` and each folder above it. A local dependency's own `package.json` is read too, so
//! what it points at is followed.
//!
//! What the install copies is hashed whole: a `file:` tarball, or every tracked file in a `file:`
//! directory. What it links (`link:`, `portal:`) is source, like a workspace package: its
//! `package.json` is hashed and followed, and the rest is the job's `inputs`. Remote specs
//! (versions, tags, `npm:` aliases, git and tarball URLs, `workspace:`, `catalog:`) are pinned
//! by the lockfile, which is an input already.
use super::custom::resolve;
use crate::modules::in_path;
use crate::modules::paths::{anchored, dirs_up};
use anyhow::{Context, Result};
use serde_json::Value as Json;
use serde_yaml::Value as Yaml;
use spec::{Local, locals};
use std::collections::BTreeSet;
use std::path::Path;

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

/// Input patterns for every file the manifests point at, relative to the project root.
pub fn manifest_inputs(root: &Path, path: &str) -> Result<Vec<String>> {
    let mut manifests: Vec<String> = dirs_up(path)
        .iter()
        .map(|dir| in_path(dir, "package.json"))
        .collect();
    for file in crate::pathspec::list_files(root, &in_path(path, "**/package.json"))? {
        manifests.push(file.to_string_lossy().replace('\\', "/"));
    }
    let mut found = BTreeSet::new();
    let mut read = BTreeSet::new();
    while let Some(manifest) = manifests.pop() {
        if !read.insert(manifest.clone()) {
            continue;
        }
        package_json(root, &manifest, &mut found, &mut manifests)?;
    }
    for dir in dirs_up(path) {
        pnpm_workspace(root, &dir, &mut found, &mut manifests)?;
    }
    // A local dependency a workspace file names has a manifest of its own.
    while let Some(manifest) = manifests.pop() {
        if read.insert(manifest.clone()) {
            package_json(root, &manifest, &mut found, &mut manifests)?;
        }
    }
    Ok(found.into_iter().collect())
}

/// Where a manifest's references are found, and the manifests to read next.
struct Refs<'a> {
    root: &'a Path,
    /// The folder of the manifest; its paths are relative to it.
    dir: &'a str,
    manifest: &'a str,
    found: &'a mut BTreeSet<String>,
    next: &'a mut Vec<String>,
}

impl Refs<'_> {
    fn spec(&mut self, key: &str, spec: &str) -> Result<()> {
        for local in locals(spec) {
            self.local(key, local)?;
        }
        Ok(())
    }

    fn local(&mut self, key: &str, local: Local) -> Result<()> {
        match local {
            Local::Copied(path) => {
                let path = resolve(self.dir, path, key, self.manifest)?;
                self.follow(&path);
                self.found.insert(anchored(".", &path));
            }
            Local::Linked(path) => {
                let path = resolve(self.dir, path, key, self.manifest)?;
                self.follow(&path);
                self.found
                    .insert(anchored(".", &in_path(&path, "package.json")));
            }
            Local::File(path) => {
                let path = resolve(self.dir, path, key, self.manifest)?;
                self.found.insert(anchored(".", &path));
            }
            // The project's root is where Yarn finds its lockfile, which may be any folder
            // above the manifest: each is hashed, erring towards running.
            Local::FromProjectRoot(path) => {
                for dir in dirs_up(self.dir) {
                    let path = resolve(&dir, path, key, self.manifest)?;
                    self.found.insert(anchored(".", &path));
                }
            }
        }
        Ok(())
    }

    /// A local package's own manifest, so what it points at is hashed too.
    fn follow(&mut self, path: &str) {
        if self.root.join(path).is_dir() {
            self.next.push(in_path(path, "package.json"));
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
            self.local(&format!("{key}.{name}"), Local::File(&path))?;
        }
        Ok(())
    }
}

fn folder(file: &str) -> &str {
    file.rsplit_once('/').map_or(".", |(dir, _)| dir)
}

fn package_json(
    root: &Path,
    manifest: &str,
    found: &mut BTreeSet<String>,
    next: &mut Vec<String>,
) -> Result<()> {
    let Ok(text) = std::fs::read_to_string(root.join(manifest)) else {
        return Ok(());
    };
    let json: Json =
        serde_json::from_str(&text).with_context(|| format!("`{manifest}` isn't valid JSON"))?;
    let mut refs = Refs {
        root,
        dir: folder(manifest),
        manifest,
        found,
        next,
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

fn pnpm_workspace(
    root: &Path,
    dir: &str,
    found: &mut BTreeSet<String>,
    next: &mut Vec<String>,
) -> Result<()> {
    let config = in_path(dir, "pnpm-workspace.yaml");
    let Ok(text) = std::fs::read_to_string(root.join(&config)) else {
        return Ok(());
    };
    let yaml: Yaml = serde_yaml::from_str(&text)
        .map_err(|error| anyhow::anyhow!("`{config}` isn't valid YAML: {error}"))?;
    let mut refs = Refs {
        root,
        dir,
        manifest: &config,
        found,
        next,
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
