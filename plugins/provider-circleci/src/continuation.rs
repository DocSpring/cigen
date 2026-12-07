//! How the setup job continues the pipeline: with `planned.yml`, and the pipeline's parameters
//! (a variant flag's with the value the setup job picked).

use crate::heredoc::read_value;
use crate::yaml::run_step;
use anyhow::{Result, bail};
use serde_yaml::{Mapping, Value};

/// Where the setup job writes the pipeline's parameters for the continuation orb, which reads a
/// `parameters` value that names a file as that file's JSON.
const PARAMETERS_PATH: &str = ".circleci/parameters.json";

/// The steps that continue the pipeline with `planned.yml`: when the config declares pipeline
/// parameters, one that writes their values as JSON first, so the continued pipeline gets the
/// same values. CircleCI can't escape a value for JSON or a shell, and sets an empty value under
/// `environment:` to `<nil>`, so each value is read from a quoted heredoc (`\<<`, CircleCI's
/// escape for a literal `<<`), which keeps quotes, backslashes and `$` as they are, and goes to
/// `jq` as an argument. The `printf .` keeps the value's trailing newlines, which `$(...)` would
/// drop; then the dot and the heredoc's own last newline come off.
pub(crate) fn build_continuation_steps(
    raw_config: &Value,
    schema: &cigen::plugin::protocol::CigenSchema,
) -> Result<Vec<Value>> {
    let mut steps = Vec::new();
    let mut params = Mapping::new();
    params.insert(
        Value::String("configuration_path".into()),
        Value::String(".circleci/planned.yml".into()),
    );

    let parameters = extract_parameters(raw_config);
    if !parameters.is_empty() {
        let mut command = String::from("set -eu\n");
        let mut jq = String::from("jq -n");
        for (index, (name, type_)) in parameters.iter().enumerate() {
            if name.is_empty()
                || !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                bail!(
                    "pipeline parameter `{name}`: CircleCI parameter names hold only letters, digits, `_` and `-`"
                );
            }
            let variable = format!("v{index}");
            let value = format!("pipeline.parameters.{name}");
            // A variant's value is the one the setup job picked, not this pipeline's default, and
            // the gate's parameter says whether the setup job honoured the commit's flags.
            if name == crate::flag_gates::UNHONOURED {
                command.push_str(&crate::flag_gates::continuation_value(&variable));
            } else {
                match crate::flag_variants::for_value(schema, &value) {
                    Some(variant) => {
                        command.push_str(&crate::flag_variants::read(&variable, variant))
                    }
                    None => command.push_str(&read_value(&variable, &value)),
                }
            }
            // Booleans and integers are JSON as CircleCI writes them; anything else is a string.
            let flag = if type_ == "boolean" || type_ == "integer" {
                "--argjson"
            } else {
                "--arg"
            };
            jq.push_str(&format!(" {flag} '{name}' \"${variable}\""));
        }
        command.push_str(&format!("{jq} '$ARGS.named' > {PARAMETERS_PATH}\n"));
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
