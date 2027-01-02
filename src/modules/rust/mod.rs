//! The `rust` module: installs the toolchain `rust-toolchain.toml` names (or a channel), adds
//! components and targets, and caches cargo's downloads and `target/`.
use super::save_branch::SaveBranch;
use super::shell::check_token;
use super::{
    Context, Expansion, Module, ModuleSpec, Parameter, in_path, module_path, parse_params, paths,
};
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_yaml::Mapping;
use std::path::Path;

mod cache;
mod circleci_prune;
mod floating;
mod install;
mod msrv;
mod toolchain_file;
mod tools;

use toolchain_file::toolchain_file;

/// The toolchain files rustup reads, in the order it prefers them.
const TOOLCHAIN_FILES: &[&str] = &["rust-toolchain", "rust-toolchain.toml"];

pub const SPEC: ModuleSpec = ModuleSpec {
    name: "rust",
    summary: "Installs the Rust toolchain, its components and targets, and caches cargo's downloads and `target/`.",
    family: "rust",
    providers: &["circleci", "github"],
    reads_hashed: true,
    requires: &[],
    parameters: &[
        Parameter {
            name: "toolchain",
            default: "what `rust-toolchain.toml` or `rust-toolchain` names, else `stable`",
            meaning: "a channel or version, or `msrv` for `rust-version` in `Cargo.toml` (GitHub); with a toolchain file, this job uses it instead (`RUSTUP_TOOLCHAIN`)",
        },
        Parameter {
            name: "components",
            default: "`[]`",
            meaning: "components to add, such as `[clippy, rustfmt]`",
        },
        Parameter {
            name: "targets",
            default: "`[]`",
            meaning: "targets to add, such as `[x86_64-unknown-linux-musl]`",
        },
        Parameter {
            name: "cache",
            default: "`true`",
            meaning: "cache the cargo registry, git dependencies and `target/`",
        },
        Parameter {
            name: "path",
            default: "`.`",
            meaning: "the workspace root, where `Cargo.toml` and `Cargo.lock` are",
        },
        Parameter {
            name: "save_branch",
            default: "the repository's default branch",
            meaning: "GitHub: the only branch that saves the cargo cache; other branches restore it. `\"*\"`: every branch saves (GitHub only)",
        },
        Parameter {
            name: "tools",
            default: "`[]`",
            meaning: "GitHub: cargo tools to install with `taiki-e/install-action`, such as `[cargo-hack, cargo-deny@0.18]`; one without an exact version gets the newest release it takes in, which the job's hash covers",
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
    toolchain: Option<String>,
    #[serde(default)]
    components: Vec<String>,
    #[serde(default)]
    targets: Vec<String>,
    #[serde(default = "yes")]
    cache: bool,
    #[serde(default = "dot")]
    path: String,
    #[serde(default)]
    save_branch: Option<String>,
    #[serde(default)]
    tools: Vec<String>,
}

fn yes() -> bool {
    true
}

fn dot() -> String {
    ".".to_string()
}

/// Where the toolchain comes from.
#[derive(Debug, PartialEq)]
enum Toolchain {
    /// A toolchain file, relative to the project root.
    File(String),
    Channel(String),
    /// `toolchain: msrv`: the `rust-version` in `Cargo.toml`, as read when loading.
    Msrv(msrv::Msrv),
}

struct Rust {
    path: String,
    toolchain: Toolchain,
    components: Vec<String>,
    targets: Vec<String>,
    cache: bool,
    /// The branches that save the cache on GitHub.
    save_branch: SaveBranch,
    /// `Cargo.lock`, or `Cargo.toml` for a crate that doesn't commit its lockfile.
    lockfile: String,
    /// The toolchain file a `toolchain:` channel overrides for this job, which the job then
    /// sets aside with `RUSTUP_TOOLCHAIN` (#447).
    overrides: Option<String>,
    /// The cargo tools to install (`tools`), as written.
    tools: Vec<String>,
    /// Whether the job has a hash step whose outputs hold the tools' releases.
    hashed: bool,
}

fn load(params: &Mapping, context: &Context) -> Result<Box<dyn Module>> {
    let root = context.root;
    let params: Params = parse_params(params)?;
    let save_branch =
        SaveBranch::parse(params.save_branch.as_deref(), None, context.default_branch)?;
    let path = module_path(&params.path, root)?;
    if !crate::tree::is_file(root, Path::new(&in_path(&path, "Cargo.toml")))? {
        bail!("there's no `Cargo.toml` in `{path}`; set `path:` to the workspace root");
    }
    let file = toolchain_file(&path, root)?;
    let overrides = file.clone().filter(|_| params.toolchain.is_some());
    // A job's own channel wins over the file (a nightly job for `cargo fmt`'s unstable options
    // beside a pinned stable): rustup reads `RUSTUP_TOOLCHAIN` before any toolchain file.
    let toolchain = match (
        file.filter(|_| params.toolchain.is_none()),
        params.toolchain,
    ) {
        (Some(_), Some(_)) => unreachable!("the file is dropped when `toolchain:` is set"),
        (Some(file), None) => {
            // Without a channel rustup uses the runner's default toolchain, which moves when
            // the image does, and the hash couldn't say which one that was.
            let text = crate::tree::read_file(root, Path::new(&file))?;
            if crate::hashing::floating::rust_channel_from_text(&text, Path::new(&file))?.is_none()
            {
                bail!(
                    "`{file}` names no channel, so rustup would use whatever toolchain the runner has as its default; add `channel = \"stable\"` (or a version) under `[toolchain]`"
                );
            }
            Toolchain::File(file)
        }
        (None, Some(channel)) if channel == "msrv" => Toolchain::Msrv(msrv::read(&path, root)?),
        (None, channel) => {
            let channel = channel.unwrap_or_else(|| "stable".to_string());
            check_token("toolchain", &channel, "")?;
            // The install step removes `toolchains/<channel>` when an uninstall fails: `..`
            // would be rustup's whole home. rustup never names a toolchain this way.
            if channel.starts_with('.') {
                bail!(
                    "`toolchain: {channel}` isn't a toolchain: name a channel such as `stable`, `nightly` or `1.85.0`"
                );
            }
            Toolchain::Channel(channel)
        }
    };
    for component in &params.components {
        check_token("components", component, "")?;
    }
    for target in &params.targets {
        check_token("targets", target, "")?;
    }
    tools::check(&params.tools)?;
    // A `Cargo.lock` git doesn't track (ignored, as libraries often keep it) isn't the lockfile:
    // CI's checkout never has it.
    let committed_lock = in_path(&path, "Cargo.lock");
    let lockfile = if crate::tree::is_file(root, Path::new(&committed_lock))? {
        committed_lock
    } else {
        in_path(&path, "Cargo.toml")
    };
    Ok(Box::new(Rust {
        path,
        toolchain,
        components: params.components,
        targets: params.targets,
        cache: params.cache,
        save_branch,
        lockfile,
        overrides,
        tools: params.tools,
        hashed: context.hashed,
    }))
}

impl Module for Rust {
    fn missing_lockfile(&self, root: &Path) -> Option<super::lockfile_note::MissingLockfile> {
        // Cargo reads the lockfile at the workspace root, in `path` or a folder above it.
        super::lockfile_note::MissingLockfile::unless_found(
            root,
            &self.path,
            &["Cargo.lock"],
            true,
            "cargo",
        )
    }

    fn resolved(&self) -> serde_json::Value {
        let toolchain = match &self.toolchain {
            Toolchain::File(file) => serde_json::json!({ "file": file }),
            Toolchain::Channel(channel) => serde_json::json!({ "channel": channel }),
            // The version is in the job's hash as a pin, read from the commit being hashed.
            Toolchain::Msrv(msrv) => serde_json::json!({ "msrv": msrv.file }),
        };
        let mut resolved = serde_json::json!({
            "path": self.path,
            "toolchain": toolchain,
            "components": self.components,
            "targets": self.targets,
            "cache": self.cache,
            "save_branch": self.save_branch.resolved(),
            "lockfile": self.lockfile,
        });
        // Only when set, so the jobs that had no override keep their hashes.
        if let Some(file) = &self.overrides {
            resolved["overrides"] = serde_json::json!(file);
        }
        if !self.tools.is_empty() {
            resolved["tools"] = serde_json::json!(self.tools);
        }
        resolved
    }

    fn inputs(&self) -> Vec<String> {
        // Cargo reads the workspace's manifest and lockfile and every `.cargo/config.toml` from
        // `path` up to the root, and rustup the nearest toolchain file.
        const FILES: &[&str] = &[
            "Cargo.toml",
            "Cargo.lock",
            "rust-toolchain",
            "rust-toolchain.toml",
            ".cargo/config.toml",
            ".cargo/config",
        ];
        let mut inputs = paths::in_dirs_up(&self.path, FILES);
        // Under `path`, at any depth too: a step can `cd` into a nested workspace (a fuzz
        // crate) that reads its own lockfile, config and toolchain file.
        inputs.extend(
            FILES
                .iter()
                .map(|file| in_path(&self.path, &format!("**/{file}"))),
        );
        if let Toolchain::File(file) = &self.toolchain {
            let (dir, name) = file.rsplit_once('/').unwrap_or((".", file));
            inputs.push(paths::anchored(dir, name));
        }
        inputs.sort();
        inputs.dedup();
        inputs
    }

    fn floating(
        &self,
        root: &Path,
        _providers: &[String],
    ) -> Result<Vec<crate::hashing::floating::FloatingPin>> {
        let mut pins = floating::pins(&self.toolchain, &self.path, root)?;
        pins.extend(self.tools.iter().map(|tool| {
            crate::hashing::floating::FloatingPin::cargo_tool(tool.clone(), &self.path)
        }));
        Ok(pins)
    }

    fn expand(&self, provider: &str) -> Result<Expansion> {
        self.check_msrv_provider(provider)?;
        let mut expansion = Expansion {
            before: vec![self.install_step(provider)],
            ..Default::default()
        };
        if self.cache {
            let (before, after) = self.cache_steps(provider)?;
            expansion.before.extend(before);
            expansion.after.extend(after);
        }
        expansion.before.extend(self.tools_step(provider)?);
        Ok(expansion)
    }
}

#[cfg(test)]
mod tests;
