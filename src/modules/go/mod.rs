//! The `go` module: Go at the version the project pins, its modules downloaded (`go mod
//! download`), and the module and build caches.
use super::{
    Context, Expansion, Module, ModuleSpec, Parameter, in_path, module_path, parse_params,
};
use crate::hashing::floating::FloatingPin;
use crate::modules::paths;
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_yaml::Mapping;
use std::path::Path;

mod env;
mod expand;
mod gomod;
mod lex;
mod links;
mod version;

pub(crate) use env::resolved as resolved_env;
use gomod::Manifest;
use version::Version;

pub const SPEC: ModuleSpec = ModuleSpec {
    name: "go",
    summary: "Installs Go, downloads the modules and caches the module and build caches.",
    family: "go",
    providers: &["github"],
    requires: &[],
    ends_with_shell: &[],
    parameters: &[
        Parameter {
            name: "version",
            default: "what `.go-version` in `path` or the nearest folder above it says, else the `toolchain` line of `go.work` or `go.mod`, else its `go` line",
            meaning: "a Go release (`1.23.4`) or a line (`1.23`, `1.23.x`)",
        },
        Parameter {
            name: "install",
            default: "`true`",
            meaning: "download the modules (`go mod download`)",
        },
        Parameter {
            name: "cache",
            default: "`true`",
            meaning: "cache the module cache (`GOMODCACHE`) and the build cache (`GOCACHE`)",
        },
        Parameter {
            name: "test_cache",
            default: "`false`",
            meaning: "replay `go test` results the restored build cache holds (`ok (cached)`), rather than running the tests again",
        },
        Parameter {
            name: "path",
            default: "`.`",
            meaning: "the directory holding `go.mod`",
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
    #[serde(default = "yes")]
    install: bool,
    #[serde(default = "yes")]
    cache: bool,
    #[serde(default)]
    test_cache: bool,
    #[serde(default = "dot")]
    path: String,
}

fn yes() -> bool {
    true
}

fn dot() -> String {
    ".".to_string()
}

struct Go {
    path: String,
    version: Version,
    /// The `go.work` the go command finds from `path`, if any (workspace mode).
    workspace: Option<String>,
    install: bool,
    cache: bool,
    /// Whether `go test` may replay results from the restored build cache.
    test_cache: bool,
    /// The folders, relative to the project root, of the other modules the go command reads:
    /// those `go.work` uses and the local targets of `replace` directives.
    folders: Vec<String>,
    /// The `go.sum` files the cache key covers: `path`'s, `go.work.sum` and the workspace
    /// modules'.
    sums: Vec<String>,
    /// Other files the go command reads: the workspace file `GOWORK` names ([`env`]), its
    /// `vendor/modules.txt`, and the symbolic links on the way to `folders` ([`links`]).
    extra_inputs: Vec<String>,
    hashed: bool,
}

fn load(params: &Mapping, context: &Context) -> Result<Box<dyn Module>> {
    Ok(Box::new(load_go(params, context)?))
}

fn load_go(params: &Mapping, context: &Context) -> Result<Go> {
    let root = context.root;
    let params: Params = parse_params(params)?;
    if params.test_cache && !params.cache {
        bail!(
            "`test_cache: true` replays test results from the cache, which `cache: false` turns off; remove one of them"
        );
    }
    let path = module_path(&params.path, root)?;
    links::refuse_in_path(root, &path)?;
    let go_work = env::workspace(&context.env)?;
    let gomod_file = in_path(&path, "go.mod");
    let gomod = gomod::read(root, &gomod_file)?;
    let workspace = match &go_work {
        env::Workspace::Find => find_workspace(root, &path)?,
        env::Workspace::Off => None,
        env::Workspace::File(file) => match gomod::read(root, file)? {
            Some(manifest) => Some((file.clone(), manifest)),
            None => bail!(
                "`GOWORK` names `{file}`, which the repository doesn't have; commit it, or fix the path"
            ),
        },
    };
    if gomod.is_none() && workspace.is_none() {
        if let Some(error) = crate::modules::in_unchecked_submodule(root, &path) {
            return Err(error);
        }
        bail!(
            "there's no `{gomod_file}` and no `go.work` in `{path}` or a folder above it; commit `go.mod` (a file git ignores doesn't count), or set `path:` to the module's directory"
        );
    }
    // In workspace mode the go command reads `go.work`'s `go` and `toolchain` lines, not
    // `go.mod`'s.
    let manifest: Option<(&str, &Manifest)> = match (&workspace, &gomod) {
        (Some((file, work)), _) => Some((file.as_str(), work)),
        (None, Some(module)) => Some((gomod_file.as_str(), module)),
        (None, None) => None,
    };
    let version = version::go(root, &path, params.version.as_deref(), manifest)?;

    let mut extra_inputs = Vec::new();
    let mut passed_links = Vec::new();
    let mut local = |file: &str, dir: &str, named: &str| -> Result<String> {
        let (folder, passed) = links::resolve(root, file, &gomod::folder(file, dir, named)?)?;
        passed_links.extend(passed.iter().map(|link| paths::anchored(".", link)));
        Ok(folder)
    };
    let mut folders = Vec::new();
    let mut sums = vec![in_path(&path, "go.sum")];
    let mut main_modules = vec![(gomod_file.clone(), path.clone(), gomod)];
    if let Some((file, work)) = &workspace {
        let dir = parent(file);
        sums.push(format!("{file}.sum"));
        extra_inputs.push(paths::anchored(".", &format!("{file}.sum")));
        extra_inputs.push(paths::anchored(".", file));
        extra_inputs.push(paths::anchored(&dir, "vendor/modules.txt"));
        for used in &work.uses {
            let folder = local(file, &dir, used)?;
            sums.push(in_path(&folder, "go.sum"));
            let module_file = in_path(&folder, "go.mod");
            let module = gomod::read(root, &module_file)?;
            main_modules.push((module_file, folder.clone(), module));
            folders.push(folder);
        }
        for target in &work.replaces {
            folders.push(local(file, &dir, target)?);
        }
    }
    // Every main module's local replacements apply: the module's own, or each workspace
    // module's.
    for (file, dir, module) in &main_modules {
        for target in module.iter().flat_map(|module| &module.replaces) {
            folders.push(local(file, dir, target)?);
        }
    }
    folders.retain(|folder| *folder != path);
    folders.sort();
    folders.dedup();
    sums.sort();
    sums.dedup();
    extra_inputs.extend(passed_links);
    extra_inputs.sort();
    extra_inputs.dedup();
    Ok(Go {
        path,
        version,
        workspace: workspace.map(|(file, _)| file),
        install: params.install,
        cache: params.cache,
        test_cache: params.test_cache,
        folders,
        sums,
        extra_inputs,
        hashed: context.hashed,
    })
}

/// The `go.work` the go command uses from `path`: in `path` or the nearest folder above it.
fn find_workspace(root: &Path, path: &str) -> Result<Option<(String, Manifest)>> {
    for dir in paths::dirs_up(path) {
        let file = in_path(&dir, "go.work");
        if let Some(manifest) = gomod::read(root, &file)? {
            return Ok(Some((file, manifest)));
        }
    }
    Ok(None)
}

/// The folder `file` is in, relative to the project root.
fn parent(file: &str) -> String {
    file.rsplit_once('/')
        .map_or(".".to_string(), |(dir, _)| dir.to_string())
}

impl Module for Go {
    fn resolved(&self) -> serde_json::Value {
        serde_json::json!({
            "path": self.path,
            "version": self.version.spec,
            "version_source": self.version.source,
            "workspace": self.workspace,
            "install": self.install,
            "cache": self.cache,
            "test_cache": self.test_cache,
            "folders": self.folders,
        })
    }

    fn inputs(&self) -> Vec<String> {
        let mut inputs = paths::in_dirs_up(&self.path, &[".go-version", "go.work", "go.work.sum"]);
        for dir in std::iter::once(&self.path).chain(&self.folders) {
            inputs.push(paths::anchored(dir, "go.mod"));
            inputs.push(paths::anchored(dir, "go.sum"));
        }
        // `go build` checks `vendor/modules.txt` against `go.mod` when there's a `vendor`.
        inputs.push(paths::anchored(&self.path, "vendor/modules.txt"));
        inputs.extend(self.extra_inputs.iter().cloned());
        inputs.sort();
        inputs.dedup();
        inputs
    }

    /// Go's version, resolved to the newest release it takes in.
    fn floating(&self, _root: &Path, _providers: &[String]) -> Result<Vec<FloatingPin>> {
        Ok(vec![FloatingPin::go(self.version.spec.clone(), &self.path)])
    }

    fn expand(&self, provider: &str) -> Result<Expansion> {
        match provider {
            "github" => Ok(self.github()),
            other => bail!(
                "the go module supports GitHub Actions only, not `{other}`; generate this job for GitHub, or install Go with the job's own steps"
            ),
        }
    }
}

#[cfg(test)]
mod tests;
