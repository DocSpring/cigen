//! The `playwright` module: Playwright's browsers, and on Linux the system packages they need,
//! with those packages' `.deb` files kept in a cache (on GitHub, one only `save_branch` writes).
use super::node::manager::{self, Manager};
use super::paths::dirs_up;
use super::save_branch::SaveBranch;
use super::{
    Context, Expansion, Module, ModuleSpec, Parameter, in_path, module_path, parse_params,
};
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_yaml::Mapping;
use std::path::Path;

mod circleci;
mod expand;

/// The browsers `playwright install` accepts.
const BROWSERS: &[&str] = &[
    "chrome",
    "chromium",
    "chromium-headless-shell",
    "firefox",
    "msedge",
    "webkit",
];

pub const SPEC: ModuleSpec = ModuleSpec {
    name: "playwright",
    summary: "Installs Playwright's browsers and the system packages they need, with the packages' .deb files cached so a slow apt mirror doesn't stall the job.",
    family: "node",
    providers: &["circleci", "github"],
    reads_hashed: false,
    requires: &["node"],
    parameters: &[
        Parameter {
            name: "browsers",
            default: "`[chromium]`",
            meaning: "the browsers to install: `chromium`, `chromium-headless-shell`, `firefox`, `webkit`, `chrome` or `msedge`",
        },
        Parameter {
            name: "system_deps",
            default: "`true`",
            meaning: "install the system packages the browsers need (`--with-deps`)",
        },
        Parameter {
            name: "deb_cache",
            default: "`true`",
            meaning: "keep those packages' `.deb` files in the cache (with `system_deps`)",
        },
        Parameter {
            name: "save_branch",
            default: "the repository's default branch: on CircleCI, `default_branch`",
            meaning: "on GitHub, the only branch that saves the browser and `.deb` caches, which other branches restore; on CircleCI, the branch whose caches other branches fall back to. `\"*\"`: every branch saves (GitHub only)",
        },
        Parameter {
            name: "path",
            default: "`.`",
            meaning: "the directory whose `package.json` depends on Playwright",
        },
    ],
    readme: include_str!("README.md"),
    skill: include_str!("SKILL.md"),
    load,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default = "chromium")]
    browsers: Vec<String>,
    #[serde(default = "yes")]
    system_deps: bool,
    #[serde(default)]
    deb_cache: Option<bool>,
    #[serde(default)]
    save_branch: Option<String>,
    #[serde(default = "dot")]
    path: String,
}

fn chromium() -> Vec<String> {
    vec!["chromium".to_string()]
}

fn yes() -> bool {
    true
}

fn dot() -> String {
    ".".to_string()
}

struct Playwright {
    path: String,
    browsers: Vec<String>,
    system_deps: bool,
    deb_cache: bool,
    save_branch: SaveBranch,
    /// How the project runs a package's binary: `npx --no --`, `pnpm exec` or `yarn`. None of
    /// them downloads Playwright when it isn't installed.
    exec: &'static str,
    /// The lockfile that pins Playwright, relative to the project root: in `path`, or in the
    /// workspace root above it.
    lockfile: String,
}

fn load(params: &Mapping, context: &Context) -> Result<Box<dyn Module>> {
    let root = context.root;
    let params: Params = parse_params(params)?;
    let path = module_path(&params.path, root)?;
    let package_json = in_path(&path, "package.json");
    let Some(text) = crate::tree::read_to_string(root, Path::new(&package_json))? else {
        if let Some(error) = super::in_unchecked_submodule(root, &path) {
            return Err(error);
        }
        bail!(
            "there's no `package.json` in `{path}`; set `path:` to the directory whose `package.json` depends on Playwright"
        );
    };
    if !text.contains("\"@playwright/test\"") && !text.contains("\"playwright\"") {
        bail!(
            "`{package_json}` doesn't depend on `@playwright/test` or `playwright`; add it, or set `path:` to the package that does"
        );
    }
    if params.browsers.is_empty() {
        bail!("`browsers` is empty; list at least one, such as `[chromium]`");
    }
    for browser in &params.browsers {
        if !BROWSERS.contains(&browser.as_str()) {
            bail!(
                "unknown browser `{browser}`; use {}",
                BROWSERS
                    .iter()
                    .map(|b| format!("`{b}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }
    if params.deb_cache == Some(true) && !params.system_deps {
        bail!(
            "`deb_cache: true` needs `system_deps: true`; there are no system packages to cache without it"
        );
    }
    let save_branch =
        SaveBranch::parse(params.save_branch.as_deref(), None, context.default_branch)?;
    let workspace = workspace_root(root, &path)?;
    let manager = manager::detect(root, &workspace, None)?.manager;
    let exec = match manager {
        Manager::Npm => "npx --no --",
        Manager::Pnpm => "pnpm exec",
        Manager::Yarn => "yarn",
    };
    Ok(Box::new(Playwright {
        path,
        browsers: params.browsers,
        system_deps: params.system_deps,
        deb_cache: params.deb_cache.unwrap_or(true) && params.system_deps,
        save_branch,
        exec,
        lockfile: in_path(&workspace, manager.lockfile()),
    }))
}

/// The folder that says which package manager `path` uses: the nearest one, from `path` up,
/// whose `package.json` has `packageManager` or that has a lockfile. A workspace member has
/// neither, so it's the workspace root.
fn workspace_root(root: &Path, path: &str) -> Result<String> {
    let decides = |dir: &str| -> Result<bool> {
        let pinned = crate::tree::read_to_string(root, Path::new(&in_path(dir, "package.json")))?
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .is_some_and(|json| json.get("packageManager").is_some());
        if pinned {
            return Ok(true);
        }
        for manager in [Manager::Npm, Manager::Pnpm, Manager::Yarn] {
            if crate::tree::is_file(root, Path::new(&in_path(dir, manager.lockfile())))? {
                return Ok(true);
            }
        }
        Ok(false)
    };
    for dir in dirs_up(path) {
        if decides(&dir)? {
            return Ok(dir);
        }
    }
    Ok(path.to_string())
}

impl Module for Playwright {
    fn resolved(&self) -> serde_json::Value {
        serde_json::json!({
            "path": self.path,
            "browsers": self.browsers,
            "system_deps": self.system_deps,
            "deb_cache": self.deb_cache,
            "save_branch": self.save_branch.resolved(),
            "exec": self.exec,
            "lockfile": self.lockfile,
        })
    }

    fn inputs(&self) -> Vec<String> {
        // The lockfile pins Playwright, and so the browsers and system packages it installs;
        // Playwright reads its config when the tests run.
        let mut inputs: Vec<String> = ["package.json", "playwright.config.*"]
            .iter()
            .map(|file| in_path(&self.path, file))
            .collect();
        inputs.push(self.lockfile.clone());
        inputs.sort();
        inputs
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
                "the playwright module supports GitHub Actions and CircleCI, not `{other}`; install the browsers with a run step there"
            ),
        }
    }
}

#[cfg(test)]
mod tests;
