//! The steps of the CircleCI-style commands a job calls, read as its own.

use super::{Starts, Walk, parameters};
use crate::schema::CigenConfig;
use anyhow::Result;
use std::collections::BTreeSet;

impl Walk<'_> {
    /// The steps of each of `commands`, and their parameters' defaults. `calls` is every step
    /// that may call one, for the values its parameters may take.
    pub(super) fn commands(
        &mut self,
        config: &CigenConfig,
        commands: &BTreeSet<String>,
        calls: &[serde_json::Value],
        starts: &Starts,
    ) -> Result<()> {
        for name in commands {
            let command = &config.commands[name];
            self.parameters = parameters::values(name, command, calls);
            self.command = Some(name.clone());
            self.value(&serde_json::to_value(&command.steps)?, starts)?;
            self.parameters.clear();
            // A parameter's default fills `<< parameters.x >>` when a call leaves it out, so
            // it's read like any other step string (a call's own values are in its step). It's
            // never a step of its own, so a `vouch` in it counts for nothing.
            self.depth += 1;
            for parameter in command.parameters.values() {
                if let Some(default) = &parameter.default {
                    self.value(&serde_json::to_value(default)?, starts)?;
                }
            }
            self.depth -= 1;
            self.command = None;
        }
        Ok(())
    }
}
