//! A job's `needs`: its own, and the install job it takes cigen from.
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

/// Writes `job`'s `needs` into `job_map`, with `cigen_from`, the install job it takes cigen
/// from, if any.
pub(super) fn insert_needs(job: &JobDefinition, cigen_from: Option<&str>, job_map: &mut Mapping) {
    if !job.needs.is_empty() {
        job_map.insert(
            Value::String("needs".into()),
            Value::Sequence(job.needs.iter().cloned().map(Value::String).collect()),
        );
    }

    // A job that takes cigen from the install job waits for it.
    if let Some(builder) = cigen_from {
        let needs_key = Value::String("needs".into());
        match job_map.get_mut(&needs_key) {
            Some(Value::Sequence(seq)) => {
                if !seq
                    .iter()
                    .any(|value| matches!(value, Value::String(s) if s == builder))
                {
                    seq.push(Value::String(builder.into()));
                }
            }
            _ => {
                job_map.insert(
                    needs_key,
                    Value::Sequence(vec![Value::String(builder.into())]),
                );
            }
        }
    }
}
