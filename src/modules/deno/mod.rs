//! The `deno` module: Deno at the version the project pins, and the `DENO_DIR` cache (#1086).
use super::{
    Context, Expansion, Module, ModuleSpec, Parameter, in_path, module_path, parse_params,
};
use crate::hashing::floating::FloatingPin;
use crate::modules::paths;
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_yaml::Mapping;
use std::path::Path;

mod expand;
mod version;

use version::Version;

pub const SPEC: ModuleSpec = ModuleSpec {
    name: "deno",
    summary: "Installs Deno at the version the project pins and caches `DENO_DIR`.",
    family: "",
    providers: &["github"],
    reads_hashed: true,
    requires: &[],
    parameters: &[
        Parameter {
            name: "version",
            default: "what `.dvmrc` in `path` or the nearest folder above it says, else the `deno` line of `.tool-versions` there",
            meaning: "a Deno release (`2.1.4`) or a line (`2`, `2.x`, `2.1`, `2.1.x`), maybe with a leading `v`",
        },
        Parameter {
            name: "cache",
            default: "`true`",
            meaning: "cache `DENO_DIR`, the modules and packages Deno downloads, keyed by `deno.lock` (else `deno.json` or `deno.jsonc`) in `path`; with none of them, there's no cache",
        },
        Parameter {
            name: "path",
            default: "`.`",
            meaning: "the directory holding `deno.json` or `deno.lock`",
        },
    ],
    readme: include_str!("README.md"),
    skill: include_str!("SKILL.md"),
    load,
};

/// The files a cache key may name, in order: the lockfile, else the config files.
const LOCK: &str = "deno.lock";
const CONFIGS: [&str; 2] = ["deno.json", "deno.jsonc"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default)]
    version: Option<String>,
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

struct Deno {
    path: String,
    version: Version,
    /// The files in `path` the cache key hashes: `deno.lock`, else the config files there. Empty
    /// when `cache: false`, or when `path` has none of them: a key with nothing to hash would be
    /// one every branch shares, so there's no cache then.
    key_files: Vec<String>,
    hashed: bool,
}

fn load(params: &Mapping, context: &Context) -> Result<Box<dyn Module>> {
    Ok(Box::new(load_deno(params, context)?))
}

fn load_deno(params: &Mapping, context: &Context) -> Result<Deno> {
    let root = context.root;
    let params: Params = parse_params(params)?;
    let path = module_path(&params.path, root)?;
    let version = version::deno(root, &path, params.version.as_deref())?;
    let key_files = if params.cache {
        key_files(root, &path)?
    } else {
        Vec::new()
    };
    Ok(Deno {
        path,
        version,
        key_files,
        hashed: context.hashed,
    })
}

/// `deno.lock` in `path` if CI's checkout has it, else the config files it has there.
fn key_files(root: &Path, path: &str) -> Result<Vec<String>> {
    let has = |file: &str| -> Result<bool> {
        crate::tree::is_file(root, Path::new(&in_path(path, file)))
    };
    if has(LOCK)? {
        return Ok(vec![in_path(path, LOCK)]);
    }
    let mut files = Vec::new();
    for file in CONFIGS {
        if has(file)? {
            files.push(in_path(path, file));
        }
    }
    Ok(files)
}

impl Module for Deno {
    fn resolved(&self) -> serde_json::Value {
        serde_json::json!({
            "path": self.path,
            "version": self.version.spec,
            "version_source": self.version.source,
            "cache": self.key_files,
        })
    }

    fn inputs(&self) -> Vec<String> {
        let mut inputs = paths::in_dirs_up(&self.path, &[".dvmrc", ".tool-versions"]);
        for file in std::iter::once(LOCK).chain(CONFIGS) {
            inputs.push(paths::anchored(&self.path, file));
        }
        inputs.sort();
        inputs.dedup();
        inputs
    }

    /// Deno's version, resolved to the newest stable release it takes in.
    fn floating(&self, _root: &Path, _providers: &[String]) -> Result<Vec<FloatingPin>> {
        Ok(vec![FloatingPin::deno(
            self.version.spec.clone(),
            &self.path,
        )])
    }

    fn expand(&self, provider: &str) -> Result<Expansion> {
        match provider {
            "github" => Ok(self.github()),
            other => bail!(
                "the deno module supports GitHub Actions only, not `{other}`; generate this job for GitHub, or install Deno with the job's own steps"
            ),
        }
    }
}

#[cfg(test)]
mod tests;
