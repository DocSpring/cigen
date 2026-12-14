//! The `cigen_plan` job's outputs: each planned job's plan and hash, what its hash step takes
//! from the plan, the entry a restoring job restores, and the commit a stand-in's job's skip
//! reuses (#642).
use super::Planning;
use crate::context::Context;
use serde_yaml::{Mapping, Value};

/// The output that holds every planned job's plan, as a JSON object.
pub(super) const PLANS: &str = "plans";

pub(super) fn outputs(planning: &Planning, context: &Context) -> Mapping {
    let mut outputs = Mapping::new();
    for (name, value) in super::queue::plan_outputs(planning, context) {
        outputs.insert(Value::String(name), Value::String(value));
    }
    // Every plan in one output, which the gate reads (`gate.rs`).
    outputs.insert(
        Value::String(PLANS.into()),
        Value::String(format!("${{{{ steps.decide.outputs.{PLANS} }}}}")),
    );
    for name in planning.planned.keys() {
        outputs.insert(
            Value::String(format!("plan_{name}")),
            Value::String(format!("${{{{ steps.decide.outputs.plan_{name} }}}}")),
        );
        outputs.insert(
            Value::String(format!("hash_{name}")),
            Value::String(format!("${{{{ steps.hashes.outputs.hash_{name} }}}}")),
        );
        // The exact entry a job that restores this one's outputs restores.
        if planning.saves_own_record(name) {
            outputs.insert(
                Value::String(format!("matched_{name}")),
                Value::String(format!(
                    "${{{{ steps.lookup_{name}.outputs.cache-matched-key }}}}"
                )),
            );
        }
    }
    // The Node releases each planned job with modules hashed, which it installs, and the
    // manifests its Rust channels and the commits its action refs resolved to, and what its
    // command inputs printed, which it hashes without fetching or running them.
    for (name, job) in &planning.planned {
        let mut names = Vec::new();
        if !job.modules_digest.is_empty() {
            names.push(format!("node_releases_{name}"));
        }
        if planning.hashes_rust_channels(job) {
            names.push(format!("rust_channels_{name}"));
        }
        if planning.resolves_action_refs(job) {
            names.push(format!("action_refs_{name}"));
        }
        if planning.hashes_commands(job) {
            names.push(format!("command_outputs_{name}"));
        }
        for output in names {
            outputs.insert(
                Value::String(output.clone()),
                Value::String(format!("${{{{ steps.hashes.outputs.{output} }}}}")),
            );
        }
    }
    // The commit whose pass a stand-in's job's skip reuses, or nothing (`passed.rs` in `cigen
    // plan`).
    for job in planning.stand_ins() {
        let name = &job.id;
        outputs.insert(
            Value::String(format!("passed_sha_{name}")),
            Value::String(format!("${{{{ steps.decide.outputs.passed_sha_{name} }}}}")),
        );
    }
    outputs
}
