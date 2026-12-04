//! The `rust` module: installs the toolchain `rust-toolchain.toml` names (or a channel), adds
//! components and targets, and caches cargo's downloads and `target/`.
use super::shell::check_token;
use super::{
    Context, Expansion, Module, ModuleSpec, Parameter, in_path, module_path, parse_params, paths,
};
use crate::schema::{
    RestoreCacheDefinition, RunCommand, RunStep, SaveCacheDefinition, Step, UsesStep,
};
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_yaml::Mapping;
use std::collections::BTreeMap;
use std::path::Path;

mod floating;

/// `Swatinem/rust-cache` v2.9.3.
const RUST_CACHE: &str = "Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0";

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
            meaning: "a channel or version; setting it when a toolchain file exists is an error",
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
}

fn load(params: &Mapping, context: &Context) -> Result<Box<dyn Module>> {
    let root = context.root;
    let params: Params = parse_params(params)?;
    let path = module_path(&params.path, root)?;
    if !root.join(in_path(&path, "Cargo.toml")).is_file() {
        bail!("there's no `Cargo.toml` in `{path}`; set `path:` to the workspace root");
    }
    let toolchain = match (toolchain_file(&path, root)?, params.toolchain) {
        (Some(file), Some(channel)) => {
            bail!("`toolchain: {channel}` and `{file}` both pin the toolchain; remove one")
        }
        (Some(file), None) => {
            // Without a channel rustup uses the runner's default toolchain, which moves when
            // the image does, and the hash couldn't say which one that was.
            if crate::hashing::floating::rust_channel_from_file(&root.join(&file))?.is_none() {
                bail!(
                    "`{file}` names no channel, so rustup would use whatever toolchain the runner has as its default; add `channel = \"stable\"` (or a version) under `[toolchain]`"
                );
            }
            Toolchain::File(file)
        }
        (None, channel) => {
            let channel = channel.unwrap_or_else(|| "stable".to_string());
            check_token("toolchain", &channel, "")?;
            Toolchain::Channel(channel)
        }
    };
    for component in &params.components {
        check_token("components", component, "")?;
    }
    for target in &params.targets {
        check_token("targets", target, "")?;
    }
    let lockfile = ["Cargo.lock", "Cargo.toml"]
        .iter()
        .map(|file| in_path(&path, file))
        .find(|file| root.join(file).is_file())
        .expect("Cargo.toml exists");
    Ok(Box::new(Rust {
        path,
        toolchain,
        components: params.components,
        targets: params.targets,
        cache: params.cache,
        lockfile,
    }))
}

/// The toolchain file rustup would read in `path`: the nearest one in it or a parent, up to
/// the project root.
fn toolchain_file(path: &str, root: &Path) -> Result<Option<String>> {
    let mut dir = Some(path.to_string());
    while let Some(current) = dir {
        let found: Vec<String> = TOOLCHAIN_FILES
            .iter()
            .map(|file| in_path(&current, file))
            .filter(|file| root.join(file).is_file())
            .collect();
        match found.as_slice() {
            [] => {}
            [file] => return Ok(Some(file.clone())),
            _ => bail!(
                "`{}` and `{}` both pin the toolchain; remove one",
                found[0],
                found[1]
            ),
        }
        dir = match current.rsplit_once('/') {
            Some((parent, _)) => Some(parent.to_string()),
            None if current != "." => Some(".".to_string()),
            None => None,
        };
    }
    Ok(None)
}

impl Rust {
    fn install_command(&self) -> String {
        let mut lines = Vec::new();
        if self.path != "." {
            lines.push(format!("cd {}", self.path));
        }
        match &self.toolchain {
            Toolchain::File(_) => {
                lines.push("rustup toolchain install".to_string());
                // `install` keeps a channel the runner image already has, however old, so the job
                // would build with an older release than the one its hash resolved.
                lines.push(
                    "rustup update --no-self-update \"$(rustup show active-toolchain | cut -d' ' -f1)\""
                        .to_string(),
                );
                if !self.components.is_empty() {
                    lines.push(format!(
                        "rustup component add {}",
                        self.components.join(" ")
                    ));
                }
                if !self.targets.is_empty() {
                    lines.push(format!("rustup target add {}", self.targets.join(" ")));
                }
            }
            Toolchain::Channel(channel) => {
                let mut install = format!("rustup toolchain install {channel} --profile minimal");
                if !self.components.is_empty() {
                    install.push_str(&format!(" --component {}", self.components.join(",")));
                }
                if !self.targets.is_empty() {
                    install.push_str(&format!(" --target {}", self.targets.join(",")));
                }
                lines.push(install);
                lines.push(format!("rustup default {channel}"));
            }
        }
        lines.join("\n") + "\n"
    }

    fn install_step(&self) -> Step {
        Step::Run(RunStep {
            run: RunCommand::Command(self.install_command()),
            name: Some("Install Rust toolchain".to_string()),
            env: BTreeMap::new(),
            condition: None,
            extra: BTreeMap::new(),
        })
    }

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
    fn resolved(&self) -> serde_json::Value {
        let toolchain = match &self.toolchain {
            Toolchain::File(file) => serde_json::json!({ "file": file }),
            Toolchain::Channel(channel) => serde_json::json!({ "channel": channel }),
        };
        serde_json::json!({
            "path": self.path,
            "toolchain": toolchain,
            "components": self.components,
            "targets": self.targets,
            "cache": self.cache,
            "lockfile": self.lockfile,
        })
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
            before: vec![self.install_step()],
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
