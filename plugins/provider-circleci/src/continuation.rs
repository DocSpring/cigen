//! The setup job's last steps: continue the pipeline with `planned.yml` through CircleCI's
//! continuation orb.
use crate::yaml::run_step;
use anyhow::{Result, bail};
use serde_yaml::{Mapping, Value};

/// Where the setup job writes the parameters it sets for the continuation orb, which reads a
/// `parameters` value that names a file as that file's JSON.
const PARAMETERS_PATH: &str = ".circleci/parameters.json";

/// The steps that continue the pipeline with `planned.yml`. CircleCI passes the pipeline's
/// parameters on to the continued pipeline itself, and refuses one passed again when the
/// trigger set it to a value other than its default ("Conflicting pipeline parameters.", in
/// CircleCI's dynamic config docs; seen on real CircleCI), so the continuation passes only the
/// parameter the setup job sets: [`crate::flag_gates::UNHONOURED`], when the config declares it.
pub(crate) fn build_continuation_steps(raw_config: &Value) -> Result<Vec<Value>> {
    let mut steps = Vec::new();
    let mut params = Mapping::new();
    params.insert(
        Value::String("configuration_path".into()),
        Value::String(".circleci/planned.yml".into()),
    );

    let parameters = extract_parameters(raw_config);
    for (name, _) in &parameters {
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            bail!(
                "pipeline parameter `{name}`: CircleCI parameter names hold only letters, digits, `_` and `-`"
            );
        }
    }
    let unhonoured = crate::flag_gates::UNHONOURED;
    if parameters.iter().any(|(name, _)| name == unhonoured) {
        let mut command = String::from("set -eu\n");
        command.push_str(&crate::flag_gates::continuation_value("v0"));
        command.push_str(&format!(
            "jq -n --argjson '{unhonoured}' \"$v0\" '$ARGS.named' > {PARAMETERS_PATH}\n"
        ));
        steps.push(run_step("Write pipeline parameters", &command, None));
        params.insert(
            Value::String("parameters".into()),
            Value::String(PARAMETERS_PATH.into()),
        );
    }

    let mut wrapper = Mapping::new();
    wrapper.insert(
        Value::String("continuation/continue".into()),
        Value::Mapping(params),
    );
    steps.push(Value::Mapping(wrapper));
    Ok(steps)
}

pub(crate) fn extract_parameters(raw: &Value) -> Vec<(String, String)> {
    raw.as_mapping()
        .and_then(|map| map.get(&Value::String("parameters".into())))
        .and_then(Value::as_mapping)
        .map(|mapping| {
            mapping
                .iter()
                .filter_map(|(k, v)| {
                    let name = k.as_str()?.to_string();
                    let type_ = v
                        .as_mapping()
                        .and_then(|m| m.get(&Value::String("type".into())))
                        .and_then(|t| t.as_str())
                        .unwrap_or("string")
                        .to_string();
                    Some((name, type_))
                })
                .collect()
        })
        .unwrap_or_default()
}
