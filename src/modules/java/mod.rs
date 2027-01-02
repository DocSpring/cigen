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

mod action_steps;
pub mod actions;
mod circleci;
mod distributions;
mod expand;
mod mvn;
mod pom;
mod poms;
mod properties;
mod read;
#[cfg(test)]
mod tests;
mod version;

use version::Java as Version;

pub const SPEC: ModuleSpec = ModuleSpec {
    name: "java",
    summary: "Installs a JDK and caches Maven's downloads, leaving the project's own artifacts out.",
    family: "java",
    providers: &["circleci", "github"],
    reads_hashed: true,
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
            default: "the repository's default branch: on CircleCI, `default_branch`",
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

/// The start of a run step's command in the local repository, which may not be there yet.
const IN_REPOSITORY: &str = "cd \"$HOME/.m2/repository\" 2>/dev/null || exit 0\n";

/// Removes what would let a restored repository answer for a remote one. Maven checks a SNAPSHOT
/// or a version range again only once a day (`updatePolicy`), going by the time in
/// `resolver-status.properties`, so a SNAPSHOT restored from a cache saved an hour ago would stand
/// in for a newer one a fresh runner gets. `*.lastUpdated` marks a download that failed.
/// `_remote.repositories` stays: it records which repository an artifact came from, and without it
/// Maven takes the artifact as installed locally, which any repository may serve. A cache could
/// then hand a build an artifact the configured repositories no longer have.
const REMOVE_SNAPSHOTS: &str = "find . -type d -name '*-SNAPSHOT' -prune -exec rm -rf {} +\nfind . -type f \\( -name '*.lastUpdated' -o -name resolver-status.properties \\) -exec rm -f {} +\n";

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
    /// The folders in the local repository the cache leaves out: each pom's
    /// `<group path>/<artifactId>`, then each of `exclude_groups`, sorted.
    removed: Vec<String>,
    exclude_groups: Vec<String>,
    /// Every pom the project reads, relative to the project root.
    poms: Vec<String>,
    /// Parent poms in the repository that aren't the project's, such as one above `path`.
    parents: Vec<String>,
    /// Settings files `.mvn/maven.config` names.
    settings: Vec<String>,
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
    let mut removed = project.artifacts;
    removed.extend(params.exclude_groups.iter().map(|group| pom::folder(group)));
    removed.sort();
    removed.dedup();
    if params.save_branch.is_some() && !params.cache {
        bail!(
            "`save_branch` names the branch that saves the caches; set `cache: true`, or remove it"
        );
    }
    for parent in &project.parents {
        super::shell::check_token("a parent pom's path", parent, "/")?;
    }
    let wrapper = crate::tree::is_file(root, Path::new(&in_path(&path, WRAPPER)))?;
    let settings = mvn::named_files(root, &path)?;
    Ok(Java {
        path,
        version,
        cache: params.cache,
        removed,
        exclude_groups: params.exclude_groups,
        poms: project.poms,
        parents: project.parents,
        settings,
        wrapper,
        save_branch: SaveBranch::parse(
            params.save_branch.as_deref(),
            None,
            context.default_branch,
        )?,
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
            "removed": self.removed,
            "exclude_groups": self.exclude_groups,
            "poms": self.poms,
            "parents": self.parents,
            "settings": self.settings,
            "wrapper": self.wrapper,
            "save_branch": self.save_branch.resolved(),
        })
    }

    fn inputs(&self) -> Vec<String> {
        let mut inputs = paths::in_dirs_up(
            &self.path,
            &[".java-version", ".tool-versions", ".sdkmanrc"],
        );
        // Every pom under `path`, a module's that isn't named `pom.xml` too, the parent poms
        // above them, and Maven's own settings: `.mvn/` (`maven.config`, `jvm.config`,
        // extensions, the wrapper) here and above, the files `maven.config` names, and the
        // wrapper scripts.
        inputs.push(in_path(&self.path, "**/pom.xml"));
        for file in self.poms.iter().chain(&self.parents).chain(&self.settings) {
            inputs.push(paths::anchored(".", file));
        }
        inputs.extend(mvn::folders(&self.path));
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
    /// The files outside `path` the repository's cache key covers beside [`KEY_FILES`]: parent
    /// poms, and `.mvn/extensions.xml` in each folder above.
    fn key_files_above(&self) -> Vec<String> {
        let mut files = self.parents.clone();
        for dir in paths::dirs_up(&self.path).iter().skip(1) {
            files.push(in_path(dir, ".mvn/extensions.xml"));
        }
        files
    }

    /// The run step's command that removes the project's own artifacts, and `exclude_groups`,
    /// from the local repository.
    fn remove_own(&self) -> String {
        let mut command = format!("{IN_REPOSITORY}rm -rf");
        for folder in &self.removed {
            command.push_str(&format!(" \\\n  {folder}"));
        }
        command.push('\n');
        command
    }

    /// The run step's command after the restore and before the save: the project's artifacts,
    /// then every SNAPSHOT and Maven's markers. After the restore too, for a cache saved by an
    /// older cigen.
    fn clean(&self) -> String {
        format!("{}{REMOVE_SNAPSHOTS}", self.remove_own())
    }
}
