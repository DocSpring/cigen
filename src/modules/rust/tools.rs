//! The `rust` module's cargo tools (`tools:`), installed by one `taiki-e/install-action` step
//! after the toolchain and the cache.
//!
//! A tool with an exact version (`cargo-deny@0.18.3`) is installed as written. Any other tool
//! gets the release the hash step resolved it to (`cargo_tool_release_<digest>`), the one the
//! job's hash covers, so a job never installs a tool newer than the one its hash names. Without
//! a hash step, or when the release couldn't be resolved (the hash is then used once, so the job
//! runs), install-action gets the tool as written.

use super::Rust;
use crate::hashing::floating::cargo_tool_output;
use crate::modules::steps::uses;
use crate::schema::Step;
use anyhow::{Result, bail};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// `taiki-e/install-action`, pinned.
const INSTALL_ACTION: &str = crate::actions::INSTALL_ACTION;

/// Fails for a tool cigen can't resolve, or one listed twice, when loading the module.
pub(super) fn check(tools: &[String]) -> Result<()> {
    for tool in tools {
        crate::hashing::floating::check_cargo_tool(tool)?;
    }
    let mut names: Vec<&str> = tools
        .iter()
        .map(|tool| tool.split_once('@').map_or(tool.as_str(), |(name, _)| name))
        .collect();
    names.sort_unstable();
    if let Some(pair) = names.windows(2).find(|pair| pair[0] == pair[1]) {
        bail!("`tools:` lists `{}` twice; list each tool once", pair[0]);
    }
    Ok(())
}

impl Rust {
    pub(super) fn tools_step(&self, provider: &str) -> Result<Option<Step>> {
        if self.tools.is_empty() {
            return Ok(None);
        }
        if provider != "github" {
            bail!(
                "`tools:` installs with `taiki-e/install-action`, which runs on GitHub Actions only; on {provider}, install the tools in a step of the job (`cargo install --locked cargo-hack@0.6.48`)"
            );
        }
        let tools: Vec<String> = self.tools.iter().map(|tool| self.tool(tool)).collect();
        let mut with = BTreeMap::new();
        with.insert("tool".to_string(), Value::from(tools.join(",")));
        Ok(Some(uses("Install cargo tools", INSTALL_ACTION, with)))
    }

    /// The tool as install-action takes it: the release the hash step resolved, else as written.
    fn tool(&self, tool: &str) -> String {
        let (name, version) = tool.split_once('@').unwrap_or((tool, ""));
        let exact = version.split('-').next().unwrap_or("").split('.').count() == 3;
        if !self.hashed || exact {
            return tool.to_string();
        }
        let output = format!(
            "steps.compute_hash.outputs.{}",
            cargo_tool_output(&self.path, tool)
        );
        format!("${{{{ {output} && format('{name}@{{0}}', {output}) || '{tool}' }}}}")
    }
}
