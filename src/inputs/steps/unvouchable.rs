//! Steps that can't hold a vouch, after a vouched step cigen couldn't read (#518): a `uses:`
//! step (an action, local `./…` or `docker://`) or a `- modules:` step may run a program the
//! vouched step replaced (`ln -sf "$PWD/tools/go" /usr/local/bin/go`, then
//! `golangci-lint-action` runs `go`), and cigen reads nothing of what it runs, so the job always
//! runs. Such a step can only move before the vouched step.

use super::{Starts, Walk};
use crate::schema::Job;
use anyhow::Result;
use serde_json::{Map, Value};

impl Walk<'_> {
    /// The job's own steps, in the order they run. Steps a module added are left out (their text
    /// is cigen's own), except that one a `- modules:` step placed makes the job run after an
    /// unread vouched step ([`Walk::unvouchable_after`]), as the `- modules:` step itself does
    /// before modules expand. The steps modules add before the job's own run before any vouched
    /// step. Those they add after it (CircleCI's `save_cache`, kache's `Stop kache`) are left
    /// out: `save_cache` runs nothing in the job's shell, and `Stop kache` ignores its program's
    /// failure (`|| true`) and otherwise runs only `rm` and `mkdir`, which a later step of the
    /// job's own may run too.
    pub(super) fn own_steps(&mut self, job: &Job, starts: &Starts) -> Result<()> {
        for (index, step) in job.steps.iter().enumerate() {
            let step = serde_json::to_value(step)?;
            if !job.module_steps.contains(&index) {
                self.value(&step, starts)?;
            } else if job.placed_module_steps.contains(&index)
                && let Value::Object(map) = &step
            {
                let placed = "`- modules:` (the steps it places)".to_string();
                self.unvouchable_after(map, Some(placed));
            }
        }
        Ok(())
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
