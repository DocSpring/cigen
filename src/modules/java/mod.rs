//! The `java` module: a JDK through `actions/setup-java`, and Maven's local repository and
//! wrapper cached by cigen, with the project's own artifacts left out of the cache.
use super::save_branch::SaveBranch;
use super::{
    Context, Expansion, Module, ModuleSpec, Parameter, in_path, module_path, parse_params, paths,
};
use crate::hashing::floating::FloatingPin;
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_yaml::Mapping;
use std::path::Path;

mod circleci;
mod distributions;
mod expand;
mod pom;
mod properties;
#[cfg(test)]
mod tests;
mod version;

use version::Java as Version;

pub const SPEC: ModuleSpec = ModuleSpec {
    name: "java",
    summary: "Installs a JDK and caches Maven's downloads, leaving the project's own artifacts out.",
    family: "java",
    providers: &["circleci", "github"],
    requires: &[],
    parameters: &[
        Parameter {
            name: "version",
            default: "what `.java-version`, `.tool-versions` or `.sdkmanrc` in `path` or the nearest folder above it says, else an error",
            meaning: "a Java version: a feature release (`21`), a line (`21.0`, `21.0.5`) or a release with its build (`21.0.5+11`); version files beside it must name the same version",
        },
        Parameter {
            name: "distribution",
            default: "the one the version file names (`java=21-tem`, `java temurin-21`), else `temurin`",
            meaning: "the JDK distribution setup-java installs (`temurin`, `zulu`, `corretto`, ...); cigen resolves loose versions for `temurin` only",
        },
        Parameter {
            name: "cache",
            default: "`true`",
            meaning: "cache Maven's local repository (`~/.m2/repository`), the wrapper's Maven (`~/.m2/wrapper/dists`) and, on GitHub, the JDK",
        },
        Parameter {
            name: "exclude_groups",
            default: "`[]`",
            meaning: "more groupIds to leave out of the cached repository, beside the ones the project's poms build",
        },
        Parameter {
            name: "path",
            default: "`.`",
            meaning: "the directory holding the root `pom.xml`",
        },
        Parameter {
            name: "save_branch",
            default: "the repository's default branch on GitHub, `main` on CircleCI",
            meaning: "on GitHub, the only branch that saves the caches, which other branches restore; on CircleCI, the only branch whose saves other branches restore. `\"*\"`: every branch saves (GitHub only)",
        },
    ],
    readme: include_str!("README.md"),
    skill: include_str!("SKILL.md"),
    load,
};

/// The files Maven's cache key covers, as setup-java v6.3.0 keys its Maven cache, under `path`.
const KEY_FILES: &[&str] = &[
    "**/pom.xml",
    "**/.mvn/wrapper/maven-wrapper.properties",
    "**/.mvn/extensions.xml",
];

/// The wrapper's settings, whose distribution `~/.m2/wrapper/dists` holds.
const WRAPPER: &str = ".mvn/wrapper/maven-wrapper.properties";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    distribution: Option<String>,
    #[serde(default = "yes")]
    cache: bool,
    #[serde(default)]
    exclude_groups: Vec<String>,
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

struct Java {
    path: String,
    version: Version,
    cache: bool,
    /// The groupIds the project's poms build, then `exclude_groups`, sorted.
    groups: Vec<String>,
    exclude_groups: Vec<String>,
    /// Every pom the project reads, relative to the project root.
    poms: Vec<String>,
    /// Whether `path` has the Maven wrapper's settings.
    wrapper: bool,
    save_branch: SaveBranch,
    hashed: bool,
}

fn load(params: &Mapping, context: &Context) -> Result<Box<dyn Module>> {
    Ok(Box::new(load_java(params, context)?))
}

fn load_java(params: &Mapping, context: &Context) -> Result<Java> {
    let root = context.root;
    let params: Params = parse_params(params)?;
    let path = module_path(&params.path, root)?;
    let version = version::detect(
        root,
        &path,
        params.version.as_deref(),
        params.distribution.as_deref(),
    )?;
    for group in &params.exclude_groups {
        pom::check_group(group).map_err(|error| anyhow::anyhow!("`exclude_groups`: {error:#}"))?;
    }
    let project = pom::project(root, &path)?;
    let mut groups = project.groups;
    groups.extend(params.exclude_groups.iter().cloned());
    groups.sort();
    groups.dedup();
    if params.save_branch.is_some() && !params.cache {
        bail!(
            "`save_branch` names the branch that saves the caches; set `cache: true`, or remove it"
        );
    }
    let wrapper = crate::tree::is_file(root, Path::new(&in_path(&path, WRAPPER)))?;
    Ok(Java {
        path,
        version,
        cache: params.cache,
        groups,
        exclude_groups: params.exclude_groups,
        poms: project.poms,
        wrapper,
        save_branch: SaveBranch::parse(params.save_branch.as_deref(), None)?,
        hashed: context.hashed,
    })
}

impl Module for Java {
    fn resolved(&self) -> serde_json::Value {
        serde_json::json!({
            "path": self.path,
            "version": self.version.spec,
            "version_source": self.version.source,
            "version_files": self.version.files,
            "distribution": self.version.distribution,
            "cache": self.cache,
            "groups": self.groups,
            "exclude_groups": self.exclude_groups,
            "poms": self.poms,
            "wrapper": self.wrapper,
            "save_branch": self.save_branch.resolved(),
        })
    }

    fn inputs(&self) -> Vec<String> {
        let mut inputs = paths::in_dirs_up(
            &self.path,
            &[".java-version", ".tool-versions", ".sdkmanrc"],
        );
        // Every pom under `path`, a module's that isn't named `pom.xml` too, and Maven's own
        // settings: `.mvn/` (`maven.config`, `jvm.config`, extensions, the wrapper) and the
        // wrapper scripts.
        inputs.push(in_path(&self.path, "**/pom.xml"));
        inputs.extend(self.poms.iter().map(|pom| paths::anchored(".", pom)));
        inputs.push(in_path(&self.path, ".mvn/**"));
        for script in ["mvnw", "mvnw.cmd"] {
            inputs.push(paths::anchored(&self.path, script));
        }
        inputs.sort();
        inputs.dedup();
        inputs
    }

    /// A loose Temurin version, resolved to the newest release it takes in, for GitHub, where
    /// setup-java installs it. On CircleCI the image decides, and its tag is hashed as a pin.
    fn floating(&self, _root: &Path, providers: &[String]) -> Result<Vec<FloatingPin>> {
        if self.version.floats() && providers.iter().any(|provider| provider == "github") {
            return Ok(vec![FloatingPin::temurin(
                self.version.spec.clone(),
                &self.path,
            )]);
        }
        Ok(Vec::new())
    }

    fn expand(&self, provider: &str) -> Result<Expansion> {
        match provider {
            "github" => Ok(self.github()),
            "circleci" => self.circleci(),
            other => bail!("the java module doesn't support provider `{other}`"),
        }
    }
}

impl Java {
    /// The run step's command that removes the project's own groups from the local repository.
    fn remove_own_groups(&self) -> String {
        let mut lines: Vec<String> = self
            .groups
            .iter()
            .map(|group| format!("rm -rf \"$HOME/.m2/repository/{}\"", pom::folder(group)))
            .collect();
        lines.push(String::new());
        lines.join("\n")
    }
}
