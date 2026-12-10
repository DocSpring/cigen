//! Which package manager a Node project uses, and its version.
use crate::modules::in_path;
use anyhow::{Context as _, Result, bail};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Manager {
    Npm,
    Pnpm,
    Yarn,
}

impl Manager {
    pub fn name(self) -> &'static str {
        match self {
            Manager::Npm => "npm",
            Manager::Pnpm => "pnpm",
            Manager::Yarn => "yarn",
        }
    }

    pub fn lockfile(self) -> &'static str {
        match self {
            Manager::Npm => "package-lock.json",
            Manager::Pnpm => "pnpm-lock.yaml",
            Manager::Yarn => "yarn.lock",
        }
    }

    fn parse(name: &str) -> Result<Self> {
        match name {
            "npm" => Ok(Manager::Npm),
            "pnpm" => Ok(Manager::Pnpm),
            "yarn" => Ok(Manager::Yarn),
            "bun" => bail!("the node module doesn't support Bun yet"),
            other => bail!("unknown package manager `{other}`; use `npm`, `pnpm` or `yarn`"),
        }
    }
}

/// A package manager and the version `packageManager` pins (pnpm and Yarn always have one).
#[derive(Debug, Clone, PartialEq)]
pub struct PackageManager {
    pub manager: Manager,
    pub version: Option<String>,
    /// The `.tool-versions` that pins Yarn 1 when `packageManager` doesn't (`yarn1.rs`): Corepack
    /// installs that version, and the file is an input.
    pub pinned_by: Option<String>,
}

impl PackageManager {
    /// Yarn 1, which installs with `--frozen-lockfile` rather than `--immutable`.
    pub fn is_yarn_classic(&self) -> bool {
        self.manager == Manager::Yarn
            && self
                .version
                .as_deref()
                .is_some_and(|version| version.starts_with("1."))
    }
}

/// The package manager for the project in `path`: `packageManager` in its `package.json`, the
/// `package_manager` parameter, or the one lockfile present.
pub fn detect(root: &Path, path: &str, given: Option<&str>) -> Result<PackageManager> {
    let package_json = in_path(path, "package.json");
    let text = crate::tree::read_file(root, Path::new(&package_json))?;
    let json: serde_json::Value = serde_json::from_str(&text)
        .with_context(|| format!("`{package_json}` isn't valid JSON"))?;
    let pinned = match json.get("packageManager") {
        None => None,
        Some(serde_json::Value::String(spec)) => Some(parse_spec(spec, &package_json)?),
        Some(_) => {
            bail!("`packageManager` in `{package_json}` must be a string such as `pnpm@9.15.0`")
        }
    };
    let given = given.map(Manager::parse).transpose()?;
    let found = match (pinned, given) {
        (Some(pinned), Some(given)) if pinned.manager != given => bail!(
            "`package_manager: {}` but `packageManager` in `{package_json}` says `{}`; remove the parameter",
            given.name(),
            pinned.manager.name()
        ),
        (Some(pinned), _) => pinned,
        (None, Some(manager)) => PackageManager {
            manager,
            version: None,
            pinned_by: None,
        },
        (None, None) => PackageManager {
            manager: from_lockfiles(root, path)?,
            version: None,
            pinned_by: None,
        },
    };
    if found.manager == Manager::Yarn && found.version.is_none() {
        return super::yarn1::without_package_manager(root, path, &package_json);
    }
    if found.manager != Manager::Npm && found.version.is_none() {
        return Err(needs_package_manager(found.manager, &package_json));
    }
    Ok(found)
}

/// pnpm and Yarn 2+ install the version `packageManager` names, through Corepack.
pub(super) fn needs_package_manager(manager: Manager, package_json: &str) -> anyhow::Error {
    anyhow::anyhow!(
        "{} needs a version in `packageManager` in `{package_json}`, such as `\"packageManager\": \"{}@<version>\"` (Corepack's convention)",
        manager.name(),
        manager.name()
    )
}

/// `pnpm@9.15.0+sha512.…` → pnpm, `9.15.0`.
fn parse_spec(spec: &str, package_json: &str) -> Result<PackageManager> {
    let Some((name, version)) = spec.split_once('@') else {
        bail!(
            "`packageManager` in `{package_json}` is `{spec}`; write `<name>@<version>`, such as `pnpm@9.15.0`"
        );
    };
    let version = version.split('+').next().unwrap_or(version);
    super::super::shell::check_token("packageManager version", version, "")?;
    Ok(PackageManager {
        manager: Manager::parse(name)?,
        version: Some(version.to_string()),
        pinned_by: None,
    })
}

fn from_lockfiles(root: &Path, path: &str) -> Result<Manager> {
    let mut found = Vec::new();
    for manager in [Manager::Npm, Manager::Pnpm, Manager::Yarn] {
        if crate::tree::is_file(root, Path::new(&in_path(path, manager.lockfile())))? {
            found.push(manager);
        }
    }
    match found.as_slice() {
        [manager] => Ok(*manager),
        [] => bail!(
            "can't tell the package manager: `{}` has no `packageManager` and `{path}` has no lockfile; set `packageManager` (such as `pnpm@9.15.0`) or `package_manager:`",
            in_path(path, "package.json")
        ),
        _ => bail!(
            "`{}` and `{}` are both in `{path}`; delete the one you don't use, or set `packageManager` in `package.json`",
            found[0].lockfile(),
            found[1].lockfile()
        ),
    }
}
