//! The `python` module: Python at the version the project pins, its dependencies installed with
//! uv (`uv sync --locked`) or pip (`pip install -r`), and the package manager's download cache.
use super::save_branch::SaveBranch;
use super::{
    Context, Expansion, Module, ModuleSpec, Parameter, in_path, module_path, parse_params, paths,
    shell,
};
use crate::hashing::floating::{FloatingPin, PYTHON, UV};
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_yaml::Mapping;
use std::path::Path;

mod expand;
mod requirements;
#[cfg(test)]
mod tests;
mod uv_lock;
mod version;

use version::{Manager, Version};

pub const SPEC: ModuleSpec = ModuleSpec {
    name: "python",
    summary: "Installs Python, installs the dependencies with uv or pip and caches the downloads.",
    family: "python",
    providers: &["github"],
    reads_hashed: true,
    requires: &[],
    parameters: &[
        Parameter {
            name: "version",
            default: "what `.python-version` in `path` or the nearest folder above it says, else `requires-python` in `pyproject.toml`, else an error",
            meaning: "a Python version (`3.12`, `3.12.8`) or a PEP 440 specifier (`>=3.12`)",
        },
        Parameter {
            name: "package_manager",
            default: "`uv` with a `uv.lock` in `path`, else `pip` with a `requirements.txt` or with `install: false`",
            meaning: "`uv` or `pip`",
        },
        Parameter {
            name: "uv_version",
            default: "`required-version` in the nearest `uv.toml` or `[tool.uv]`, else `latest`",
            meaning: "the uv version (`0.13.13`, `0.13.x`, `>=0.13`, `latest`)",
        },
        Parameter {
            name: "install",
            default: "`true`",
            meaning: "install the dependencies: `uv sync --locked`, or `pip install -r` each of `requirements`",
        },
        Parameter {
            name: "groups",
            default: "`[]`",
            meaning: "with uv, dependency groups to install too (`--group`), such as `[test]`",
        },
        Parameter {
            name: "extras",
            default: "`[]`",
            meaning: "with uv, optional dependencies to install too (`--extra`)",
        },
        Parameter {
            name: "all_packages",
            default: "`false`",
            meaning: "with uv, install every member of the uv workspace (`--all-packages`)",
        },
        Parameter {
            name: "all_extras",
            default: "`false`",
            meaning: "with uv, install every optional dependency (`--all-extras`); not with `extras`",
        },
        Parameter {
            name: "only_groups",
            default: "`[]`",
            meaning: "with uv, install only these dependency groups, without the project (`--only-group`); not with `groups`",
        },
        Parameter {
            name: "requirements",
            default: "`[requirements.txt]`",
            meaning: "with pip, the requirements files to install, relative to `path`",
        },
        Parameter {
            name: "cache",
            default: "`install`'s value",
            meaning: "cache the package manager's downloads",
        },
        Parameter {
            name: "path",
            default: "`.`",
            meaning: "the directory holding `pyproject.toml` or the requirements files",
        },
        Parameter {
            name: "save_branch",
            default: "the repository's default branch",
            meaning: "the only branch that saves the download cache; other branches restore it. `\"*\"`: every branch saves",
        },
    ],
    readme: include_str!("README.md"),
    skill: include_str!("SKILL.md"),
    load,
};

/// Files in `path` that uv, pip or the build backend read when installing.
const CONFIG_FILES: &[&str] = &[
    "pyproject.toml",
    "uv.lock",
    "uv.toml",
    "setup.cfg",
    "setup.py",
    "requirements*.txt",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    package_manager: Option<String>,
    #[serde(default)]
    uv_version: Option<String>,
    #[serde(default = "yes")]
    install: bool,
    #[serde(default)]
    groups: Vec<String>,
    #[serde(default)]
    extras: Vec<String>,
    #[serde(default)]
    all_packages: bool,
    #[serde(default)]
    all_extras: bool,
    #[serde(default)]
    only_groups: Vec<String>,
    #[serde(default)]
    requirements: Option<Vec<String>>,
    #[serde(default)]
    cache: Option<bool>,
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

struct Python {
    path: String,
    version: Version,
    manager: Manager,
    /// uv's version, with uv.
    uv: Option<Version>,
    install: bool,
    groups: Vec<String>,
    extras: Vec<String>,
    /// uv's `--all-packages`: every member of the workspace. `uv.lock` lists each member as a
    /// path source, so their metadata is among the inputs already (`uv_lock::path_inputs`).
    all_packages: bool,
    all_extras: bool,
    /// uv's `--only-group`: these groups alone, without the project.
    only_groups: Vec<String>,
    /// With pip, the requirements files to install, relative to the project root.
    requirements: Vec<String>,
    cache: bool,
    /// The branches that save the download cache.
    save_branch: SaveBranch,
    /// Every file the install reads beyond `CONFIG_FILES`: included requirements files, and the
    /// metadata of uv.lock's path dependencies.
    also: Vec<String>,
    /// Why cigen can't hash what the install installs (a loose requirement), if it can't.
    unhashable: Vec<String>,
    hashed: bool,
}

fn load(params: &Mapping, context: &Context) -> Result<Box<dyn Module>> {
    Ok(Box::new(load_python(params, context)?))
}

fn load_python(params: &Mapping, context: &Context) -> Result<Python> {
    let root = context.root;
    let params: Params = parse_params(params)?;
    let path = module_path(&params.path, root)?;
    let version = version::python(root, &path, params.version.as_deref())?;
    let manager = version::manager(
        root,
        &path,
        params.package_manager.as_deref(),
        params.install,
    )?;
    // The cache holds what the install downloads, so a job that installs nothing caches nothing.
    let cache = params.cache.unwrap_or(params.install);
    if cache && !params.install {
        bail!(
            "`cache: true` caches what the install downloads; set `install: true`, or drop `cache`"
        );
    }
    for (name, set) in [
        ("all_packages", params.all_packages),
        ("all_extras", params.all_extras),
    ] {
        if manager == Manager::Pip && set {
            bail!("`{name}` is for uv; with pip, list the files to install in `requirements`");
        }
    }
    // uv refuses each pair.
    if !params.only_groups.is_empty() && !params.groups.is_empty() {
        bail!(
            "`only_groups` installs those groups without the project, and `groups` adds groups to the project; uv takes one or the other, so drop one"
        );
    }
    if params.all_extras && !params.extras.is_empty() {
        bail!("`all_extras` installs every extra already; drop `extras`, or `all_extras`");
    }
    for (name, values) in [
        ("groups", &params.groups),
        ("extras", &params.extras),
        ("only_groups", &params.only_groups),
    ] {
        if manager == Manager::Pip && !values.is_empty() {
            bail!("`{name}` is for uv; with pip, list the files to install in `requirements`");
        }
        for value in values {
            shell::check_token(name, value, "")?;
        }
    }
    let mut also = Vec::new();
    let mut unhashable = Vec::new();
    let mut requirements = Vec::new();
    let uv = match manager {
        Manager::Uv => {
            if params.requirements.is_some() {
                bail!("`requirements` is for pip; uv installs what `uv.lock` says");
            }
            let lockfile = in_path(&path, "uv.lock");
            match crate::tree::read_to_string(root, Path::new(&lockfile))? {
                Some(text) => also.extend(uv_lock::path_inputs(&text, &lockfile, &path)?),
                None if params.install => bail!(
                    "there's no `{lockfile}`, which `uv sync --locked` needs; commit it (a file git ignores doesn't count), or set `install: false`"
                ),
                None => {}
            }
            Some(version::uv(root, &path, params.uv_version.as_deref())?)
        }
        Manager::Pip => {
            if params.uv_version.is_some() {
                bail!("`uv_version` is for uv; this job installs with pip");
            }
            let files = params
                .requirements
                .unwrap_or_else(|| vec!["requirements.txt".to_string()]);
            for file in &files {
                shell::check_token("requirements", file, "/")?;
            }
            requirements = files.iter().map(|file| in_path(&path, file)).collect();
            if params.install {
                let read = requirements::read(root, &path, &files);
                unhashable = read.problems;
                also.extend(read.files.iter().map(|file| paths::anchored(".", file)));
            }
            None
        }
    };
    also.sort();
    also.dedup();
    Ok(Python {
        path,
        version,
        manager,
        uv,
        install: params.install,
        groups: params.groups,
        extras: params.extras,
        all_packages: params.all_packages,
        all_extras: params.all_extras,
        only_groups: params.only_groups,
        requirements,
        cache,
        save_branch: SaveBranch::parse(
            params.save_branch.as_deref(),
            None,
            context.default_branch,
        )?,
        also,
        unhashable,
        hashed: context.hashed,
    })
}

impl Module for Python {
    fn resolved(&self) -> serde_json::Value {
        serde_json::json!({
            "path": self.path,
            "version": self.version.spec,
            "version_source": self.version.source,
            "package_manager": self.manager.name(),
            "uv_version": self.uv.as_ref().map(|uv| &uv.spec),
            "install": self.install,
            "groups": self.groups,
            "extras": self.extras,
            "all_packages": self.all_packages,
            "all_extras": self.all_extras,
            "only_groups": self.only_groups,
            "requirements": self.requirements,
            "cache": self.cache,
            "save_branch": self.save_branch.resolved(),
            "also": self.also,
        })
    }

    fn inputs(&self) -> Vec<String> {
        let mut inputs = paths::in_dirs_up(&self.path, &[".python-version"]);
        inputs.extend(paths::in_dirs_up(&self.path, CONFIG_FILES));
        inputs.extend(self.also.iter().cloned());
        inputs.sort();
        inputs.dedup();
        inputs
    }

    /// Python's version, and uv's, each resolved to the newest release it takes in; and why the
    /// install can't be hashed, if it can't, which makes the job run every time.
    fn floating(&self, _root: &Path, _providers: &[String]) -> Result<Vec<FloatingPin>> {
        let mut pins: Vec<FloatingPin> = self
            .unhashable
            .iter()
            .map(|problem| FloatingPin::unhashable(problem.clone()))
            .collect();
        pins.push(FloatingPin::python(
            PYTHON,
            self.version.spec.clone(),
            &self.path,
        ));
        if let Some(uv) = &self.uv {
            pins.push(FloatingPin::python(UV, uv.spec.clone(), &self.path));
        }
        Ok(pins)
    }

    fn expand(&self, provider: &str) -> Result<Expansion> {
        match provider {
            "github" => Ok(self.github()),
            other => bail!("the python module doesn't support provider `{other}` yet"),
        }
    }
}
