//! The `node` module: Node, a package manager (npm, pnpm or Yarn), a frozen install and the
//! package manager's download cache.
use super::{
    Context, Expansion, Module, ModuleSpec, Parameter, in_path, module_path, parse_params,
};
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_yaml::Mapping;
use std::path::Path;

mod custom;
mod expand;
mod inputs;
pub(in crate::modules) mod manager;

use manager::{Manager, PackageManager};

/// The files that pin Node, in the order the module looks for them.
const VERSION_FILES: &[&str] = &[".nvmrc", ".node-version"];

pub const SPEC: ModuleSpec = ModuleSpec {
    name: "node",
    summary: "Installs Node and a package manager (npm, pnpm or Yarn), runs a frozen install and caches the package manager's downloads.",
    family: "node",
    providers: &["circleci", "github"],
    requires: &[],
    parameters: &[
        Parameter {
            name: "version",
            default: "what `.nvmrc` or `.node-version` in `path` or the root says, else `package.json`'s `engines.node`, else an error",
            meaning: "a Node version, or `preinstalled` for the Node the image or runner already has",
        },
        Parameter {
            name: "package_manager",
            default: "`package.json`'s `packageManager`, else the one lockfile present, else an error",
            meaning: "`npm`, `pnpm` or `yarn`",
        },
        Parameter {
            name: "install",
            default: "`true`",
            meaning: "run a frozen install (`npm ci`, `pnpm install --frozen-lockfile`, `yarn install --immutable`)",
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
}

fn yes() -> bool {
    true
}

fn dot() -> String {
    ".".to_string()
}

/// Where Node's version comes from.
#[derive(Debug, Clone, PartialEq)]
enum Version {
    /// A version file, relative to the project root, and the version it holds.
    File {
        file: String,
        version: String,
    },
    Given(String),
    /// `engines.node` in a `package.json` (relative to the project root): a range.
    Engines {
        file: String,
        range: String,
    },
    /// The Node the image or runner already has.
    Preinstalled,
}

struct Node {
    path: String,
    version: Version,
    manager: PackageManager,
    install: bool,
    cache: bool,
    /// The lockfile, relative to the project root.
    lockfile: String,
    /// Files at paths the package manager's config names (a pnpmfile, Yarn's `yarnPath`,
    /// plugins, cache and patch folders), relative to the project root.
    custom_inputs: Vec<String>,
    /// The CircleCI image's problem with the version, found when loading and reported only
    /// when expanding for CircleCI, so a GitHub-only config never sees it.
    circleci_image_error: Option<String>,
}

fn load(params: &Mapping, context: &Context) -> Result<Box<dyn Module>> {
    let root = context.root;
    let params: Params = parse_params(params)?;
    let path = module_path(&params.path, root)?;
    let package_json = in_path(&path, "package.json");
    if !root.join(&package_json).is_file() {
        bail!("there's no `package.json` in `{path}`; set `path:` to the directory that has it");
    }
    let version = match params.version.as_deref() {
        Some("preinstalled") => Version::Preinstalled,
        Some(version) => {
            if let Some(file) = version_file(&path, root)? {
                bail!("`version: {version}` and `{file}` both pin Node; remove one");
            }
            Version::Given(version.to_string())
        }
        None => match version_file(&path, root)? {
            Some(file) => {
                let version = std::fs::read_to_string(root.join(&file))?
                    .trim()
                    .to_string();
                if version.is_empty() {
                    bail!("`{file}` is empty; write a Node version in it");
                }
                Version::File { file, version }
            }
            None => match engines(root, &package_json)? {
                Some(range) => Version::Engines {
                    file: package_json.clone(),
                    range,
                },
                None => bail!(
                    "nothing pins Node's version: add `.nvmrc` (such as `22`), set `engines.node` in `{package_json}`, or set `version:` (a version, or `preinstalled` for the image's Node)"
                ),
            },
        },
    };
    let manager = manager::detect(root, &path, params.package_manager.as_deref())?;
    let lockfile = in_path(&path, manager.manager.lockfile());
    if (params.install || params.cache) && !root.join(&lockfile).is_file() {
        bail!(
            "there's no `{lockfile}`, which a frozen install and the cache need; commit it, or set `install: false` and `cache: false`"
        );
    }
    let circleci_image_error = expand::circleci_image_error(context.image, &version);
    let custom_inputs = custom::custom_inputs(root, &path)?;
    Ok(Box::new(Node {
        custom_inputs,
        path,
        version,
        manager,
        install: params.install,
        cache: params.cache,
        lockfile,
        circleci_image_error,
    }))
}

/// `engines.node` in `package_json`, if it's set.
fn engines(root: &Path, package_json: &str) -> Result<Option<String>> {
    let text = std::fs::read_to_string(root.join(package_json))?;
    let json: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| anyhow::anyhow!("`{package_json}` isn't valid JSON: {error}"))?;
    match json.pointer("/engines/node") {
        None => Ok(None),
        Some(serde_json::Value::String(range)) if !range.trim().is_empty() => {
            Ok(Some(range.trim().to_string()))
        }
        Some(other) => {
            bail!("`engines.node` in `{package_json}` is `{other}`; make it a version string")
        }
    }
}

/// The version file in `path`, else at the root. Two in one directory are an error.
fn version_file(path: &str, root: &Path) -> Result<Option<String>> {
    let mut dirs = vec![path.to_string()];
    if path != "." {
        dirs.push(".".to_string());
    }
    for dir in dirs {
        let found: Vec<String> = VERSION_FILES
            .iter()
            .map(|file| in_path(&dir, file))
            .filter(|file| root.join(file).is_file())
            .collect();
        match found.as_slice() {
            [] => continue,
            [file] => return Ok(Some(file.clone())),
            _ => bail!("`{}` and `{}` both pin Node; keep one", found[0], found[1]),
        }
    }
    Ok(None)
}

impl Module for Node {
    fn resolved(&self) -> serde_json::Value {
        let version = match &self.version {
            Version::File { file, version } => {
                serde_json::json!({ "file": file, "version": version })
            }
            Version::Given(version) => serde_json::json!({ "given": version }),
            Version::Engines { file, range } => {
                serde_json::json!({ "engines": range, "file": file })
            }
            Version::Preinstalled => serde_json::json!("preinstalled"),
        };
        serde_json::json!({
            "path": self.path,
            "version": version,
            "package_manager": self.manager.manager.name(),
            "package_manager_version": self.manager.version,
            "install": self.install,
            "cache": self.cache,
            "lockfile": self.lockfile,
            "custom_inputs": self.custom_inputs,
        })
    }

    fn inputs(&self) -> Vec<String> {
        let mut inputs = inputs::patterns(&self.path, &self.custom_inputs);
        if let Version::File { file, .. } = &self.version {
            inputs.push(file.clone());
        }
        inputs.sort();
        inputs.dedup();
        inputs
    }

    /// A loose version on GitHub, where setup-node installs it. On CircleCI the job's image
    /// decides, and its tag, which names an exact version, is in the hash already.
    fn floating(
        &self,
        _root: &Path,
        providers: &[String],
    ) -> Result<Vec<crate::hashing::floating::FloatingPin>> {
        let spec = match &self.version {
            Version::File { version, .. }
            | Version::Given(version)
            | Version::Engines { range: version, .. } => version,
            Version::Preinstalled => return Ok(Vec::new()),
        };
        if !providers.iter().any(|provider| provider == "github") {
            return Ok(Vec::new());
        }
        Ok(crate::hashing::floating::node_spec(spec)?
            .map(|_| crate::hashing::floating::FloatingPin::node(spec.clone()))
            .into_iter()
            .collect())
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
