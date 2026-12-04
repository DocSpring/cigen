//! Steps cigen adds around a job's own steps: checkout, the cigen binary, the Node runtime for
//! `act`.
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

pub(crate) fn download_cigen_step() -> Mapping {
    let mut step = Mapping::new();
    step.insert(
        Value::String("name".into()),
        Value::String("Download cigen binary".into()),
    );
    step.insert(
        Value::String("uses".into()),
        Value::String("actions/download-artifact@v4".into()),
    );
    let mut with = Mapping::new();
    with.insert(
        Value::String("name".into()),
        Value::String("cigen-bin".into()),
    );
    with.insert(
        Value::String("path".into()),
        Value::String(".cigen/bin".into()),
    );
    step.insert(Value::String("with".into()), Value::Mapping(with));
    step.insert(Value::String("continue-on-error".into()), Value::Bool(true));
    step
}

pub(crate) fn make_cigen_executable_step() -> Mapping {
    let mut step = Mapping::new();
    step.insert(
        Value::String("name".into()),
        Value::String("Prepare cigen binary".into()),
    );
    step.insert(
        Value::String("run".into()),
        Value::String("set -e\nmkdir -p .cigen/bin\nchmod +x .cigen/bin/*\n".into()),
    );
    step
}

pub(crate) fn install_node_runtime_step() -> Mapping {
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
        Value::String(
            "set -e\nif ! command -v node >/dev/null 2>&1 || ! command -v protoc >/dev/null 2>&1; then\n  apt-get update\n  apt-get install -y nodejs npm protobuf-compiler\nfi\n"
                .into(),
        ),
    );
    step
}
