//! The `node` module: Node, a package manager (npm, pnpm or Yarn), a frozen install and the
//! package manager's download cache.
use super::save_branch::SaveBranch;
use super::{
    Context, Expansion, Module, ModuleSpec, Parameter, in_path, module_path, parse_params,
};
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_yaml::Mapping;
use std::path::Path;
use version::Version;

mod cache;
mod corepack_scope;
mod custom;
mod expand;
mod image;
mod inputs;
pub(in crate::modules) mod manager;
mod manifest;
mod tool_versions;
mod version;
mod yarn1;
mod yarnrc;

use manager::{Manager, PackageManager};

/// The files that pin Node, in the order the module looks for them.
pub const SPEC: ModuleSpec = ModuleSpec {
    name: "node",
    summary: "Installs Node and a package manager (npm, pnpm or Yarn), runs a frozen install and caches the package manager's downloads.",
    family: "node",
    providers: &["circleci", "github"],
    reads_hashed: true,
    requires: &[],
    parameters: &[
        Parameter {
            name: "version",
            default: "what `.nvmrc`, `.node-version` or a `nodejs` line in `.tool-versions` in `path` or the root says, else `package.json`'s `engines.node`, else an error",
            meaning: "a Node version, or `preinstalled` for the Node the image or runner already has; version files beside it must name the same version",
        },
        Parameter {
            name: "package_manager",
            default: "`package.json`'s `packageManager`, else the one lockfile present, else an error; Yarn 1 without `packageManager` takes its version from a `yarn` line in `.tool-versions`",
            meaning: "`npm`, `pnpm` or `yarn`",
        },
        Parameter {
            name: "install",
            default: "`true`",
            meaning: "run a frozen install (`npm ci`, `pnpm install --frozen-lockfile`, `yarn install --frozen-lockfile` for Yarn 1, `yarn install --immutable`)",
        },
        Parameter {
            name: "cache",
            default: "`true`",
            meaning: "cache the package manager's downloads",
        },
        Parameter {
            name: "path",
            default: "`.`",
            meaning: "the directory holding `package.json` and the lockfile",
        },
        Parameter {
            name: "save_branch",
            default: "the repository's default branch",
            meaning: "GitHub: the only branch that saves the download cache; other branches restore it. `\"*\"`: every branch saves (GitHub only)",
        },
    ],
    readme: include_str!("README.md"),
    skill: include_str!("SKILL.md"),
    load,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    package_manager: Option<String>,
    #[serde(default = "yes")]
    install: bool,
    #[serde(default = "yes")]
    cache: bool,
    #[serde(default = "dot")]
    path: String,
    #[serde(default)]
    save_branch: Option<String>,
}

fn yes() -> bool {
    true
}

fn dot() -> String {
    ".".to_string()
}

struct Node {
    path: String,
    version: Version,
    manager: PackageManager,
    install: bool,
    cache: bool,
    /// The branches that save the download cache on GitHub.
    save_branch: SaveBranch,
    /// The lockfile, relative to the project root.
    lockfile: String,
    /// Files at paths the package manager's config names (a pnpmfile, Yarn's `yarnPath`,
    /// plugins, cache and patch folders), relative to the project root.
    custom_inputs: Vec<String>,
    /// What a manifest points the install at that cigen can't hash: the job always runs.
    unhashable: Vec<String>,
    /// The CircleCI image's problem with the version, found when loading and reported only
    /// when expanding for CircleCI, so a GitHub-only config never sees it.
    circleci_image_error: Option<String>,
    /// Whether the job has a hash step on GitHub, whose output names the release a loose
    /// version resolved to.
    hashed: bool,
}

fn load(params: &Mapping, context: &Context) -> Result<Box<dyn Module>> {
    let root = context.root;
    let params: Params = parse_params(params)?;
    let save_branch =
        SaveBranch::parse(params.save_branch.as_deref(), None, context.default_branch)?;
    let path = module_path(&params.path, root)?;
    let package_json = in_path(&path, "package.json");
    if !crate::tree::is_file(root, std::path::Path::new(&package_json))? {
        if let Some(error) = super::in_unchecked_submodule(root, &path) {
            return Err(error);
        }
        bail!("there's no `package.json` in `{path}`; set `path:` to the directory that has it");
    }
    let version = Version::find(root, &path, params.version.as_deref(), &package_json)?;
    let manager = manager::detect(root, &path, params.package_manager.as_deref())?;
    let lockfile = in_path(&path, manager.manager.lockfile());
    if (params.install || params.cache)
        && !crate::tree::is_file(root, std::path::Path::new(&lockfile))?
    {
        bail!(
            "there's no `{lockfile}`, which a frozen install and the cache need; commit it, or set `install: false` and `cache: false`"
        );
    }
    let circleci_image_error = image::circleci_image_error(context.image, &version);
    let mut custom_inputs = custom::custom_inputs(root, &path, manager.manager == Manager::Yarn)?;
    let manifest = manifest::manifest_inputs(root, &path)?;
    custom_inputs.extend(manifest.patterns);
    custom_inputs.sort();
    custom_inputs.dedup();
    Ok(Box::new(Node {
        custom_inputs,
        unhashable: manifest.problems,
        path,
        version,
        manager,
        install: params.install,
        cache: params.cache,
        save_branch,
        lockfile,
        circleci_image_error,
        hashed: context.hashed,
    }))
}

impl Module for Node {
    fn missing_lockfile(&self, root: &Path) -> Option<super::lockfile_note::MissingLockfile> {
        // A workspace's lockfile is at its root, in `path` or a folder above it.
        let manager = self.manager.manager;
        let lockfiles: &[&str] = match manager {
            Manager::Npm => &["package-lock.json", "npm-shrinkwrap.json"],
            _ => &[manager.lockfile()],
        };
        super::lockfile_note::MissingLockfile::unless_found(
            root,
            &self.path,
            lockfiles,
            true,
            manager.name(),
        )
    }

    fn resolved(&self) -> serde_json::Value {
        let version = match &self.version {
            Version::File {
                file,
                version,
                also,
                ..
            } => {
                let mut resolved = serde_json::json!({ "file": file, "version": version });
                if !also.is_empty() {
                    resolved["also"] = serde_json::json!(also);
                }
                resolved
            }
            Version::Given { version, files } if files.is_empty() => {
                serde_json::json!({ "given": version })
            }
            Version::Given { version, files } => {
                serde_json::json!({ "given": version, "files": files })
            }
            Version::Engines { file, range } => {
                serde_json::json!({ "engines": range, "file": file })
            }
            Version::Preinstalled => serde_json::json!("preinstalled"),
        };
        let mut resolved = serde_json::json!({
            "path": self.path,
            "version": version,
            "package_manager": self.manager.manager.name(),
            "package_manager_version": self.manager.version,
            "install": self.install,
            "cache": self.cache,
            "save_branch": self.save_branch.resolved(),
            "lockfile": self.lockfile,
            "custom_inputs": self.custom_inputs,
        });
        if let Some(file) = &self.manager.pinned_by {
            resolved["package_manager_file"] = serde_json::json!(file);
        }
        resolved
    }

    fn inputs(&self) -> Vec<String> {
        let mut inputs = inputs::patterns(&self.path, &self.custom_inputs);
        if let Version::File { file, also, .. } = &self.version {
            inputs.push(file.clone());
            inputs.extend(also.iter().cloned());
        }
        if let Version::Given { files, .. } = &self.version {
            inputs.extend(files.iter().cloned());
        }
        inputs.extend(self.manager.pinned_by.iter().cloned());
        inputs.sort();
        inputs.dedup();
        inputs
    }

    /// The version, when the config targets GitHub, where setup-node installs it: a loose one
    /// resolves to a release, an exact one to itself, and the hash step writes either for
    /// setup-node. On CircleCI the job's image decides, and its exact tag is in the hash already;
    /// a CircleCI job of a config that targets both providers resolves too, which can only cost a
    /// rerun.
    ///
    /// And each file a manifest points the install at that cigen can't hash, on any provider:
    /// it makes the job run every time.
    fn floating(
        &self,
        _root: &Path,
        providers: &[String],
    ) -> Result<Vec<crate::hashing::floating::FloatingPin>> {
        use crate::hashing::floating::{FloatingPin, node_spec};
        let mut pins: Vec<FloatingPin> = self
            .unhashable
            .iter()
            .map(|problem| FloatingPin::unhashable(problem.clone()))
            .collect();
        if let Some(spec) = self.version.spec()
            && providers.iter().any(|provider| provider == "github")
        {
            node_spec(spec)?;
            pins.push(FloatingPin::node(spec.to_string(), &self.path));
        }
        Ok(pins)
    }

    fn expand(&self, provider: &str) -> Result<Expansion> {
        match provider {
            "github" => Ok(self.github()),
            "circleci" => self.circleci(),
            other => bail!("the node module doesn't support provider `{other}`"),
        }
    }
}

#[cfg(test)]
mod tests;
