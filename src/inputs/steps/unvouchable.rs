//! Steps that can't hold a vouch, after a vouched step cigen couldn't read (#518): a `uses:`
//! step (an action, local `./…` or `docker://`) or a `- modules:` step may run a program the
//! vouched step replaced (`ln -sf "$PWD/tools/go" /usr/local/bin/go`, then
//! `golangci-lint-action` runs `go`), and cigen reads nothing of what it runs, so the job always
//! runs. Such a step can only move before the vouched step. A step a module adds at the end of
//! the job that runs in its shell (`Stop kache`) can't move, so it can't follow one at all.

use super::{Starts, Walk};
use crate::schema::{CigenConfig, Job, Step};
use anyhow::Result;
use serde_json::{Map, Value};
use std::collections::BTreeSet;

impl Walk<'_> {
    /// The job's own steps, in the order they run. Steps a module added are left out (their text
    /// is cigen's own), except after an unread vouched step: one a `- modules:` step placed makes
    /// the job run ([`Walk::unvouchable_after`]), as the `- modules:` step itself does before
    /// modules expand, and so does one a module adds at the end of the job that runs in the
    /// job's shell ([`Walk::module_end_steps`]). The steps modules add before the job's own run
    /// before any vouched step, and CircleCI's `save_cache` at the end runs nothing in the shell.
    pub(super) fn own_steps(
        &mut self,
        config: &CigenConfig,
        job: &Job,
        starts: &Starts,
    ) -> Result<()> {
        for (index, step) in job.steps.iter().enumerate() {
            let step = serde_json::to_value(step)?;
            if !job.module_steps.contains(&index) {
                self.value(&step, starts)?;
                continue;
            }
            // A module's step may restore a cache into the project (#602).
            self.note_opaque();
            if job.placed_module_steps.contains(&index)
                && let Value::Object(map) = &step
            {
                let placed = "`- modules:` (the steps it places)".to_string();
                self.unvouchable_after(map, Some(placed));
            }
        }
        // Read last: they run after every step of the job's own and its commands'.
        self.module_end_steps(config, job);
        Ok(())
    }

    /// The steps `job`'s modules add at its end that run in its shell (kache's `Stop kache` on
    /// CircleCI), after an unread vouched step: a program they run by name (`rm`, `mkdir`) may
    /// be one the vouched step replaced on `PATH`, and they can't move, so the job always runs.
    /// From each module's `ends_with_shell`, for the config's providers, or, once modules
    /// expanded, from the job's own steps.
    fn module_end_steps(&mut self, config: &CigenConfig, job: &Job) {
        if !self.outside_written.borrow().vouched_write {
            return;
        }
        let Some(unread) = self.unread_vouch else {
            return;
        };
        let mut names = BTreeSet::new();
        if job.module_steps.is_empty() {
            for module in &job.modules {
                let Ok(spec) = crate::modules::spec(&module.name) else {
                    continue;
                };
                for (provider, step) in spec.ends_with_shell {
                    if config.providers.iter().any(|known| known == provider) {
                        names.insert(step.to_string());
                    }
                }
            }
        } else {
            let last_own = (0..job.steps.len()).rfind(|index| !job.module_steps.contains(index));
            for (index, step) in job.steps.iter().enumerate() {
                let at_end = last_own.is_none_or(|last| index > last)
                    && !job.placed_module_steps.contains(&index);
                if let (true, Step::Run(run)) = (at_end, step) {
                    names.insert(run.name.clone().unwrap_or_default());
                }
            }
        }
        for name in names {
            let what = crate::inputs::vouched::at_end(&name);
            let why = crate::inputs::vouched::after(&what, &self.vouched[unread].step);
            self.unplaced.insert(why);
            self.vouched[unread].later.insert(what);
        }
    }

    /// The step `map`, between steps: when it's a `uses:` or `- modules:` step (or `placed`, the
    /// label of a step a `- modules:` step placed) read after a vouched step cigen couldn't read,
    /// the job always runs, and the vouched step names it in `later`.
    pub(super) fn unvouchable_after(&mut self, map: &Map<String, Value>, placed: Option<String>) {
        let what = match (placed, map.get("uses"), map.get("modules")) {
            (Some(placed), _, _) => placed,
            (None, Some(Value::String(uses)), _) => format!("`uses: {uses}`"),
            (None, None, Some(modules)) => format!("`- modules: {}`", modules_text(modules)),
            _ => return,
        };
        if !self.outside_written.borrow().vouched_write {
            return;
        }
        let Some(unread) = self.unread_vouch else {
            return;
        };
        let what = match &self.command {
            Some(command) => format!("{what} in command `{command}`"),
            None => what,
        };
        let why = crate::inputs::vouched::after(&what, &self.vouched[unread].step);
        self.unplaced.insert(why);
        self.vouched[unread].later.insert(what);
    }
}

/// The modules a `- modules:` step places, as written: `all`, or `[ruby, node]`.
fn modules_text(modules: &Value) -> String {
    match modules {
        Value::String(text) => text.clone(),
        Value::Array(names) => {
            let names: Vec<String> = (names.iter())
                .map(|name| {
                    name.as_str()
                        .map_or_else(|| name.to_string(), str::to_string)
                })
                .collect();
            format!("[{}]", names.join(", "))
        }
        other => other.to_string(),
    }
}
