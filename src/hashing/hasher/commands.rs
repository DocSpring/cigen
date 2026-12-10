//! A job's command inputs (#242), its groups' included: each one's text, `name` and timeout, and
//! what its output resolved to (`crate::hashing::command`), mixed into its hash.

use super::JobHasher;
use crate::schema::InputList;
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

impl JobHasher<'_, '_> {
    /// Mixes each command input into `hasher`, in order, and returns what each input with
    /// `name:` gives the job's steps, by name.
    pub(super) fn mix_commands(
        &mut self,
        job_id: &str,
        inputs: &InputList,
        hasher: &mut Sha256,
        also_hashed: &mut Vec<String>,
    ) -> Result<BTreeMap<String, String>> {
        let commands = self
            .config
            .command_inputs(inputs)
            .with_context(|| format!("Job '{job_id}' inputs"))?;
        let mut env = BTreeMap::new();
        for input in &commands {
            let before = crate::hashing::floating::used_once_count();
            let resolved = crate::hashing::command::resolve(input, self.base_dir);
            if crate::hashing::floating::used_once_count() > before {
                self.used_once.insert(resolved.described.clone());
            }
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
        Ok(env)
    }
}
