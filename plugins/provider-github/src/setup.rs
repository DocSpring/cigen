//! Steps cigen adds around a job's own steps: checkout and the Node runtime for `act`. Getting
//! cigen onto the runner is in `install.rs`.
use crate::yaml::parse_yaml_value;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

pub(crate) fn build_checkout_step(job: &JobDefinition) -> Mapping {
    let mut step = Mapping::new();
    step.insert(
        Value::String("name".into()),
        Value::String("Checkout repository".into()),
    );
    step.insert(
        Value::String("uses".into()),
        Value::String("actions/checkout@v4".into()),
    );

    if !job.checkout.is_empty() {
        let mut with_mapping = Mapping::new();
        for (key, value) in &job.checkout {
            with_mapping.insert(Value::String(key.clone()), parse_yaml_value(value));
        }
        step.insert(Value::String("with".into()), Value::Mapping(with_mapping));
    }

    step
}

/// Installs Node under `act`, from the shared script or inline.
pub(crate) fn install_node_runtime_step(scripts: crate::scripts::StepScripts) -> Mapping {
    let mut step = Mapping::new();
    step.insert(
        Value::String("name".into()),
        Value::String("Prepare Node runtime for actions".into()),
    );
    step.insert(
        Value::String("if".into()),
        Value::String("${{ env.ACT == 'true' }}".into()),
    );
    step.insert(
        Value::String("run".into()),
        match scripts {
            crate::scripts::StepScripts::Shared => {
                crate::scripts::run_shared(crate::scripts::ACT_NODE_SCRIPT, "")
            }
            crate::scripts::StepScripts::Inline => Value::String(crate::scripts::ACT_NODE.into()),
        },
    );
    step
}
