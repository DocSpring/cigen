//! The `rust` module: installs the toolchain `rust-toolchain.toml` names (or a channel), adds
//! components and targets, and caches cargo's downloads and `target/`.
use super::shell::check_token;
use super::{
    Context, Expansion, Module, ModuleSpec, Parameter, in_path, module_path, parse_params, paths,
};
use crate::schema::{RestoreCacheDefinition, SaveCacheDefinition, Step, UsesStep};
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_yaml::Mapping;
use std::collections::BTreeMap;
use std::path::Path;

mod floating;
mod install;
mod toolchain_file;

use toolchain_file::toolchain_file;

/// `Swatinem/rust-cache` v2.9.3.
const RUST_CACHE: &str = crate::actions::RUST_CACHE;

/// The toolchain files rustup reads, in the order it prefers them.
const TOOLCHAIN_FILES: &[&str] = &["rust-toolchain", "rust-toolchain.toml"];

pub const SPEC: ModuleSpec = ModuleSpec {
    name: "rust",
    summary: "Installs the Rust toolchain, its components and targets, and caches cargo's downloads and `target/`.",
    family: "rust",
    providers: &["circleci", "github"],
    requires: &[],
    parameters: &[
        Parameter {
            name: "toolchain",
            default: "what `rust-toolchain.toml` or `rust-toolchain` names, else `stable`",
            meaning: "a channel or version; with a toolchain file, this job uses it instead (`RUSTUP_TOOLCHAIN`)",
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
}

struct Rust {
    path: String,
    toolchain: Toolchain,
    components: Vec<String>,
    targets: Vec<String>,
    cache: bool,
    /// `Cargo.lock`, or `Cargo.toml` for a crate that doesn't commit its lockfile.
    lockfile: String,
    /// The toolchain file a `toolchain:` channel overrides for this job, which the job then
    /// sets aside with `RUSTUP_TOOLCHAIN` (#447).
    overrides: Option<String>,
}

fn load(params: &Mapping, context: &Context) -> Result<Box<dyn Module>> {
    let root = context.root;
    let params: Params = parse_params(params)?;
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
        lockfile,
        overrides,
    }))
}

impl Rust {
    fn github_cache_step(&self) -> Step {
        let mut with = BTreeMap::new();
        if self.path != "." {
            with.insert(
                "workspaces".to_string(),
                format!("{} -> target", self.path).into(),
            );
        }
        Step::Uses(UsesStep {
            name: Some("Cache cargo".to_string()),
            uses: RUST_CACHE.to_string(),
            with,
            condition: None,
            extra: BTreeMap::new(),
        })
    }

    fn circleci_cache_key(&self) -> (String, String) {
        let toolchain = match &self.toolchain {
            Toolchain::File(file) => format!("{{{{ checksum \"{file}\" }}}}"),
            Toolchain::Channel(channel) => channel.clone(),
        };
        let prefix = format!("cargo-v1-{{{{ arch }}}}-{toolchain}-");
        let key = format!("{prefix}{{{{ checksum \"{}\" }}}}", self.lockfile);
        (key, prefix)
    }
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
        };
        let mut resolved = serde_json::json!({
            "path": self.path,
            "toolchain": toolchain,
            "components": self.components,
            "targets": self.targets,
            "cache": self.cache,
            "lockfile": self.lockfile,
        });
        // Only when set, so the jobs that had no override keep their hashes.
        if let Some(file) = &self.overrides {
            resolved["overrides"] = serde_json::json!(file);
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
        floating::pins(&self.toolchain, root)
    }

    fn expand(&self, provider: &str) -> Result<Expansion> {
        let mut expansion = Expansion {
            before: vec![self.install_step(provider)],
            ..Default::default()
        };
        if !self.cache {
            return Ok(expansion);
        }
        match provider {
            "github" => expansion.before.push(self.github_cache_step()),
            "circleci" => {
                let (key, prefix) = self.circleci_cache_key();
                expansion.before.push(Step::RestoreCache {
                    restore_cache: RestoreCacheDefinition {
                        name: Some("Restore cargo cache".to_string()),
                        key: None,
                        keys: vec![key.clone(), prefix],
                        restore_keys: Vec::new(),
                        extra: BTreeMap::new(),
                    },
                });
                expansion.after.push(Step::SaveCache {
                    save_cache: SaveCacheDefinition {
                        name: Some("Save cargo cache".to_string()),
                        key: Some(key),
                        paths: vec![
                            "~/.cargo/registry".to_string(),
                            "~/.cargo/git".to_string(),
                            in_path(&self.path, "target"),
                        ],
                        extra: BTreeMap::new(),
                    },
                });
            }
            other => bail!("the rust module doesn't support provider `{other}`"),
        }
        Ok(expansion)
    }
}

#[cfg(test)]
mod tests;
