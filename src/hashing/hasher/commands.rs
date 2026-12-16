//! A job's command inputs (#242), its groups' included: each one's text, `name` and timeout, and
//! what its output resolved to (`crate::hashing::command`), mixed into its hash.

use super::JobHasher;
use crate::schema::InputList;
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// A job's command inputs, each resolved once (`crate::hashing::command::resolve`).
pub(super) struct ResolvedCommands {
    inputs: Vec<(
        crate::schema::CommandInput,
        crate::hashing::command::Resolved,
    )>,
}

impl ResolvedCommands {
    /// What each input with `name:` gives the job's steps, by name: `None` when it gave no
    /// value (a command not run). An image reference made of them is filled in from these
    /// (`ImageContext::commands`, #806).
    pub(super) fn values(&self) -> BTreeMap<String, Option<String>> {
        (self.inputs.iter())
            .filter_map(|(input, resolved)| Some((input.name.clone()?, resolved.env.clone())))
            .collect()
    }
}

impl JobHasher<'_, '_> {
    /// Resolves each command input `inputs` declare, in order.
    pub(super) fn resolve_commands(
        &mut self,
        job_id: &str,
        inputs: &InputList,
    ) -> Result<ResolvedCommands> {
        let commands = self
            .config
            .command_inputs(inputs)
            .with_context(|| format!("Job '{job_id}' inputs"))?;
        let mut resolved = Vec::new();
        for input in commands {
            let before = crate::hashing::floating::used_once_count();
            let resolution = crate::hashing::command::resolve(&input, self.base_dir);
            if crate::hashing::floating::used_once_count() > before {
                self.used_once.insert(resolution.described.clone());
            }
            resolved.push((input, resolution));
        }
        Ok(ResolvedCommands { inputs: resolved })
    }

    /// Mixes each command input into `hasher`, in order, and returns what each input with
    /// `name:` gives the job's steps, by name.
    pub(super) fn mix_commands(
        &mut self,
        commands: ResolvedCommands,
        hasher: &mut Sha256,
        also_hashed: &mut Vec<String>,
    ) -> BTreeMap<String, String> {
        let mut env = BTreeMap::new();
        for (input, resolved) in commands.inputs {
            hasher.update(b"\0command\0");
            hasher.update(input.command.as_bytes());
            hasher.update([0u8]);
            hasher.update(input.name.as_deref().unwrap_or_default().as_bytes());
            hasher.update([0u8]);
            hasher.update(input.timeout_secs().to_string().as_bytes());
            hasher.update([0u8]);
            hasher.update(resolved.value.as_bytes());
            if let (Some(name), Some(value)) = (&input.name, resolved.env) {
                env.insert(name.clone(), value);
            }
            also_hashed.push(resolved.described);
        }
        env
    }
}
