//! The `playwright` module: Playwright's browsers, and on Linux the system packages they need,
//! with those packages' `.deb` files kept in a cache that only one branch writes.
use super::node::manager::{self, Manager};
use super::shell::check_token;
use super::{
    Context, Expansion, Module, ModuleSpec, Parameter, in_path, module_path, parse_params,
};
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_yaml::Mapping;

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
    providers: &["github"],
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
            default: "`main`",
            meaning: "the only branch that saves the `.deb` cache; other branches read it",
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
    #[serde(default = "main")]
    save_branch: String,
    #[serde(default = "dot")]
    path: String,
}

fn chromium() -> Vec<String> {
    vec!["chromium".to_string()]
}

fn yes() -> bool {
    true
}

fn main() -> String {
    "main".to_string()
}

fn dot() -> String {
    ".".to_string()
}

struct Playwright {
    path: String,
    browsers: Vec<String>,
    system_deps: bool,
    deb_cache: bool,
    save_branch: String,
    /// How the project runs a package's binary: `npx`, `pnpm exec` or `yarn`.
    exec: &'static str,
    /// The package manager's lockfile name, which pins Playwright.
    lockfile: &'static str,
}

fn load(params: &Mapping, context: &Context) -> Result<Box<dyn Module>> {
    let root = context.root;
    let params: Params = parse_params(params)?;
    let path = module_path(&params.path, root)?;
    let package_json = in_path(&path, "package.json");
    let Ok(text) = std::fs::read_to_string(root.join(&package_json)) else {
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
    check_token("save_branch", &params.save_branch, "/")?;
    let manager = manager::detect(root, &path, None)?.manager;
    let exec = match manager {
        Manager::Npm => "npx",
        Manager::Pnpm => "pnpm exec",
        Manager::Yarn => "yarn",
    };
    Ok(Box::new(Playwright {
        path,
        browsers: params.browsers,
        system_deps: params.system_deps,
        deb_cache: params.deb_cache.unwrap_or(true) && params.system_deps,
        save_branch: params.save_branch,
        exec,
        lockfile: manager.lockfile(),
    }))
}

impl Module for Playwright {
    fn resolved(&self) -> serde_json::Value {
        serde_json::json!({
            "path": self.path,
            "browsers": self.browsers,
            "system_deps": self.system_deps,
            "deb_cache": self.deb_cache,
            "save_branch": self.save_branch,
            "exec": self.exec,
        })
    }

    fn inputs(&self) -> Vec<String> {
        // The lockfile pins Playwright, and so the browsers and system packages it installs;
        // Playwright reads its config when the tests run.
        let mut inputs: Vec<String> = ["package.json", self.lockfile, "playwright.config.*"]
            .iter()
            .map(|file| in_path(&self.path, file))
            .collect();
        inputs.sort();
        inputs
    }

    fn expand(&self, provider: &str) -> Result<Expansion> {
        match provider {
            "github" => Ok(self.github()),
            other => bail!(
                "the playwright module supports GitHub Actions only so far, not `{other}`; install the browsers with a run step there"
            ),
        }
    }
}

#[cfg(test)]
mod tests;
