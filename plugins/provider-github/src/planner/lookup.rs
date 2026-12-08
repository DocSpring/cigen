//! The plan job's lookup of one planned job's pass in the Actions cache: a lookup-only restore
//! of its pass key, or of its entries' prefix when it saves its own record.
use super::{Planning, marker_path, pass_key};
use serde_yaml::{Mapping, Value};

/// A lookup that errors leaves `cache-hit` unset (`continue-on-error`), and the job runs. A job
/// that saves its own record (`restore.rs`) is looked up by its entries' prefix, newest first.
pub(super) fn lookup_step(planning: &Planning, name: &str) -> Mapping {
    let hash = format!("steps.hashes.outputs.hash_{name}");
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
    step.insert("id".into(), Value::String(format!("lookup_{name}")));
    step.insert("if".into(), "${{ env.ACT != 'true' }}".into());
    step.insert("continue-on-error".into(), Value::Bool(true));
    step.insert("uses".into(), cigen::actions::CACHE_RESTORE.into());
    step.insert("with".into(), Value::Mapping(with));
    step
}
