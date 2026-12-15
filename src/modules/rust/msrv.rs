//! `toolchain: msrv`: the crate's minimum supported Rust version, from `rust-version` in its
//! `Cargo.toml`, or the workspace's when the crate inherits it (`rust-version.workspace = true`).
//!
//! The version is read again whenever the job is hashed, from the commit being hashed, so a
//! bump to `rust-version` reruns the job without a regenerate. The hash step hands the version
//! to the install step (`rust_msrv_<digest of path>`), which installs that one.

use crate::modules::in_path;
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::path::Path;

/// What `rust-version` says, and the `Cargo.toml` it's written in.
#[derive(Debug, PartialEq)]
pub(super) struct Msrv {
    pub version: String,
    pub file: String,
}

/// The `rust-version` of the crate or workspace whose `Cargo.toml` is in `path`.
pub(super) fn read(path: &str, root: &Path) -> Result<Msrv> {
    let manifest = in_path(path, "Cargo.toml");
    let table = parse(&manifest, root)?;
    let own = table
        .get("package")
        .and_then(|package| package.get("rust-version"));
    let inherits = own
        .and_then(|value| value.get("workspace"))
        .and_then(toml::Value::as_bool)
        == Some(true);
    let (value, file) = match own {
        Some(_) if inherits => {
            // `package.workspace` names the root, and Cargo doesn't search. Otherwise the search
            // starts at the crate's own manifest: one with a `[workspace]` is its own
            // workspace's root (`[package]` beside `[workspace.package]`).
            let named = table
                .get("package")
                .and_then(|package| package.get("workspace"));
            let own_root = table.contains_key("workspace").then(|| manifest.clone());
            let above = match (named, own_root) {
                (Some(named), _) => Some(named_root(&manifest, path, named, root)?),
                (None, Some(file)) => Some(file),
                (None, None) => workspace_root(path, root)?,
            };
            let file = above.with_context(|| {
                format!(
                    "`{manifest}` takes `rust-version` from its workspace, but no `Cargo.toml` above it has a `[workspace]`"
                )
            })?;
            let value = parse(&file, root)?
                .get("workspace")
                .and_then(|workspace| workspace.get("package"))
                .and_then(|package| package.get("rust-version"))
                .cloned();
            (value, file)
        }
        Some(value) => (Some(value.clone()), manifest.clone()),
        // A virtual manifest: the workspace's own value.
        None => (
            table
                .get("workspace")
                .and_then(|workspace| workspace.get("package"))
                .and_then(|package| package.get("rust-version"))
                .cloned(),
            manifest.clone(),
        ),
    };
    let Some(value) = value else {
        bail!(
            "`toolchain: msrv` installs the `rust-version` in `{file}`, which has none; add `rust-version = \"1.75\"` (your minimum supported Rust) under `[package]`, or `[workspace.package]` for a workspace"
        );
    };
    let Some(version) = value.as_str().filter(|version| plain(version)) else {
        bail!(
            "`rust-version` in `{file}` is `{value}`, which isn't a Rust version; write one such as `\"1.75\"` or `\"1.75.0\"`"
        );
    };
    Ok(Msrv {
        version: version.to_string(),
        file,
    })
}

/// `1.75` or `1.75.0`: what Cargo accepts as a `rust-version`, and nothing a shell or rustup
/// could read another way.
fn plain(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    (2..=3).contains(&parts.len())
        && parts.iter().all(|part| {
            !part.is_empty() && part.len() <= 4 && part.bytes().all(|b| b.is_ascii_digit())
        })
}

fn parse(file: &str, root: &Path) -> Result<toml::Table> {
    crate::tree::read_file(root, Path::new(file))?
        .parse()
        .with_context(|| format!("parsing `{file}`"))
}

/// The `Cargo.toml` that `package.workspace` (`named`, in `manifest`) names: a directory, from
/// the crate's directory `path`. One outside the project, or without a `[workspace]`, is an
/// error: cigen can't hash a root it can't read, nor one Cargo would refuse.
fn named_root(manifest: &str, path: &str, named: &toml::Value, root: &Path) -> Result<String> {
    let Some(relative) = named.as_str() else {
        bail!(
            "`package.workspace` in `{manifest}` is `{named}`; write the workspace root's directory, such as `\"..\"`"
        );
    };
    let mut parts: Vec<&str> = path
        .split('/')
        .filter(|part| !matches!(*part, "" | "."))
        .collect();
    for part in relative.trim_end_matches('/').split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    bail!(
                        "`package.workspace` in `{manifest}` is `{relative}`, outside the project; `toolchain: msrv` reads `rust-version` only from a workspace inside it"
                    );
                }
            }
            part => parts.push(part),
        }
    }
    let dir = if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    };
    let file = in_path(&dir, "Cargo.toml");
    if !crate::tree::is_file(root, Path::new(&file))?
        || !parse(&file, root)?.contains_key("workspace")
    {
        bail!(
            "`package.workspace` in `{manifest}` names `{relative}`, but `{file}` isn't a `Cargo.toml` with a `[workspace]`"
        );
    }
    Ok(file)
}

/// The nearest `Cargo.toml` above `path` with a `[workspace]`, as Cargo finds it past the
/// crate's own.
fn workspace_root(path: &str, root: &Path) -> Result<Option<String>> {
    let mut dir = path.to_string();
    loop {
        dir = match dir.rsplit_once('/') {
            Some((parent, _)) => parent.to_string(),
            None if dir != "." => ".".to_string(),
            None => return Ok(None),
        };
        let manifest = in_path(&dir, "Cargo.toml");
        if crate::tree::is_file(root, Path::new(&manifest))?
            && parse(&manifest, root)?.contains_key("workspace")
        {
            return Ok(Some(manifest));
        }
    }
}

impl super::Rust {
    /// The channel the install step installs, unless it's a toolchain file's: `toolchain:` as
    /// written, or for `msrv`, the version the hash step read (`"$CIGEN_RUST_MSRV"`, from
    /// [`Self::msrv_env`]). Without a hash step the job never skips, so the version read when
    /// generating is installed as written.
    pub(super) fn channel(&self) -> Option<String> {
        match &self.toolchain {
            super::Toolchain::File(_) => None,
            super::Toolchain::Channel(channel) => Some(channel.clone()),
            super::Toolchain::Msrv(_) if self.hashed => Some(format!("\"${MSRV_VAR}\"")),
            super::Toolchain::Msrv(msrv) => Some(msrv.version.clone()),
        }
    }

    /// The install step's `env:`: for `msrv` with a hash step, the version it read. It's an
    /// environment variable rather than text in the script, so the script stays the same when
    /// `rust-version` changes, and the generated workflow needs no regenerate.
    pub(super) fn msrv_env(&self) -> BTreeMap<String, String> {
        let mut env = BTreeMap::new();
        if let (super::Toolchain::Msrv(_), true) = (&self.toolchain, self.hashed) {
            env.insert(
                MSRV_VAR.to_string(),
                format!(
                    "${{{{ steps.compute_hash.outputs.{} }}}}",
                    crate::hashing::floating::rust_msrv_output(&self.path)
                ),
            );
        }
        env
    }

    /// `toolchain: msrv` needs the hash step's output, which only GitHub has.
    pub(super) fn check_msrv_provider(&self, provider: &str) -> Result<()> {
        if matches!(self.toolchain, super::Toolchain::Msrv(_)) && provider != "github" {
            bail!(
                "`toolchain: msrv` reads `rust-version` when the job is hashed and hands it to the install step, which only GitHub Actions can do; on {provider}, name the version (`toolchain: 1.75`)"
            );
        }
        Ok(())
    }
}

/// The install step's variable holding the version to install.
const MSRV_VAR: &str = "CIGEN_RUST_MSRV";

#[cfg(test)]
#[path = "msrv_tests.rs"]
mod tests;
