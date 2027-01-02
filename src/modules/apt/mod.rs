//! The `apt` module: installs Linux system packages with `apt-get`, on Linux only, with apt's
//! `.deb` files cached (`modules::debs`) so a slow mirror doesn't stall the job.
//!
//! The package list, with any pinned versions, is in the job's hash, so a changed list or pin
//! reruns the job. A package the mirror moves to a new version while the list stays the same
//! doesn't: the planner can't see the mirror's versions (#1126). Pin `name=version` when the
//! job's result depends on the exact version.
use super::save_branch::SaveBranch;
use super::{Context, Expansion, Module, ModuleSpec, Parameter, parse_params};
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_yaml::Mapping;
use std::collections::BTreeMap;

mod expand;
mod package;

pub use package::Package;

pub const SPEC: ModuleSpec = ModuleSpec {
    name: "apt",
    summary: "Installs Linux system packages with apt-get, with their .deb files cached.",
    family: "",
    providers: &["github", "circleci"],
    reads_hashed: false,
    requires: &[],
    parameters: &[
        Parameter {
            name: "packages",
            default: "required",
            meaning: "the packages to install: Debian package names, each with an optional `=<version>` (`libwebkit2gtk-4.1-dev`, `xvfb=2:21.1.12-1ubuntu1`)",
        },
        Parameter {
            name: "deb_cache",
            default: "`true`",
            meaning: "keep the packages' `.deb` files in the cache",
        },
        Parameter {
            name: "save_branch",
            default: "the repository's default branch: on CircleCI, `default_branch`",
            meaning: "on GitHub, the only branch that saves the `.deb` cache, which other branches restore; on CircleCI, the branch whose cache other branches fall back to. `\"*\"`: every branch saves (GitHub only)",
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
    packages: Vec<String>,
    #[serde(default = "yes")]
    deb_cache: bool,
    #[serde(default)]
    save_branch: Option<String>,
}

fn yes() -> bool {
    true
}

/// The module configured for one job.
pub struct Apt {
    /// Sorted by name, one entry per package.
    packages: Vec<Package>,
    deb_cache: bool,
    save_branch: SaveBranch,
}

fn load(params: &Mapping, context: &Context) -> Result<Box<dyn Module>> {
    let params: Params = parse_params(params)?;
    if params.packages.is_empty() {
        bail!("`packages` is empty; list the packages to install, such as `[libssl-dev]`");
    }
    let mut packages: BTreeMap<String, Package> = BTreeMap::new();
    for text in &params.packages {
        let package = Package::parse(text)?;
        match packages.get(&package.name) {
            Some(listed) if listed != &package => bail!(
                "`{}` is listed twice, as `{listed}` and `{package}`; list it once",
                package.name
            ),
            _ => {
                packages.insert(package.name.clone(), package);
            }
        }
    }
    Ok(Box::new(Apt {
        packages: packages.into_values().collect(),
        deb_cache: params.deb_cache,
        save_branch: SaveBranch::parse(
            params.save_branch.as_deref(),
            None,
            context.default_branch,
        )?,
    }))
}

impl Module for Apt {
    fn resolved(&self) -> serde_json::Value {
        serde_json::json!({
            "packages": self.packages.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "deb_cache": self.deb_cache,
            "save_branch": self.save_branch.resolved(),
        })
    }

    fn inputs(&self) -> Vec<String> {
        // The packages come from the mirror, not the project.
        Vec::new()
    }

    fn expand(&self, provider: &str) -> Result<Expansion> {
        match provider {
            "github" => Ok(self.github()),
            "circleci" => match self.save_branch.circleci_branch() {
                Some(branch) => Ok(self.circleci(branch)),
                None => bail!(
                    "`save_branch: \"*\"` is for GitHub Actions: on CircleCI every branch already saves under a key of its own, and `save_branch` names the branch the others fall back to; set it to a branch, such as `main`"
                ),
            },
            other => bail!(
                "the apt module supports GitHub Actions and CircleCI, not `{other}`; install the packages with a run step there"
            ),
        }
    }
}

#[cfg(test)]
mod tests;
