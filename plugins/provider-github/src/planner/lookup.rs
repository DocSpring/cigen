//! The plan job's lookup of one planned job's pass in the Actions cache: a lookup-only restore
//! of its pass key, or of its entries' prefix when it saves its own record.
use super::{Planning, marker_path, pass_key};
use serde_yaml::{Mapping, Value};

/// Job `name`'s lookup, and for a job with a stand-in (`when_skipped:`) whose pass marker the
/// plan can read, a restore of that marker after it (#642): the lookup alone decides.
pub(super) fn lookup_steps(planning: &Planning, name: &str) -> Vec<Mapping> {
    let mut steps = vec![lookup_step(planning, name)];
    let stand_in = planning.stand_ins().any(|job| job.id == name);
    if stand_in && !planning.saves_own_record(name) {
        steps.push(read_marker_step(planning, name));
    }
    steps
}

/// Restores job `name`'s pass marker when its lookup hit, so `cigen plan --github-decide` can
/// read the commit it names for the job's stand-in (`passed.rs`). The lookup that ran first is
/// lookup-only and decides alone: this restore failing (`continue-on-error`) or finding a marker
/// from before #642 leaves the commit unknown and changes no plan. A job that saves its own
/// record has no marker (its entry is its outputs), so it gets none.
fn read_marker_step(planning: &Planning, name: &str) -> Mapping {
    let hash = format!("steps.hashes.outputs.{}", planning.output("hash", name));
    let mut with = Mapping::new();
    with.insert("path".into(), Value::String(marker_path(name)));
    with.insert("key".into(), Value::String(pass_key(name, &hash)));
    let mut step = Mapping::new();
    step.insert("name".into(), Value::String(format!("Read {name}'s pass")));
    step.insert(
        "if".into(),
        Value::String(format!(
            "${{{{ env.ACT != 'true' && steps.{}.outputs.cache-hit == 'true' }}}}",
            planning.output("lookup", name)
        )),
    );
    step.insert("continue-on-error".into(), Value::Bool(true));
    step.insert("uses".into(), cigen::actions::CACHE_RESTORE.into());
    step.insert("with".into(), Value::Mapping(with));
    step
}

/// A lookup that errors leaves `cache-hit` unset (`continue-on-error`), and the job runs. A job
/// that saves its own record (`restore.rs`) is looked up by its entries' prefix, newest first.
fn lookup_step(planning: &Planning, name: &str) -> Mapping {
    let hash = format!("steps.hashes.outputs.{}", planning.output("hash", name));
    let mut with = Mapping::new();
    if planning.saves_own_record(name) {
        let prefix = super::restore::entry_prefix(name, &hash);
        with.insert(
            "path".into(),
            Value::String(super::restore::entry_path(name)),
        );
        with.insert("key".into(), Value::String(prefix.clone()));
        with.insert("restore-keys".into(), Value::String(prefix));
    } else {
        with.insert("path".into(), Value::String(marker_path(name)));
        with.insert("key".into(), Value::String(pass_key(name, &hash)));
    }
    with.insert("lookup-only".into(), Value::Bool(true));
    let mut step = Mapping::new();
    step.insert("name".into(), Value::String(format!("Look up {name}")));
    step.insert("id".into(), Value::String(planning.output("lookup", name)));
    step.insert("if".into(), "${{ env.ACT != 'true' }}".into());
    step.insert("continue-on-error".into(), Value::Bool(true));
    step.insert("uses".into(), cigen::actions::CACHE_RESTORE.into());
    step.insert("with".into(), Value::Mapping(with));
    step
}
