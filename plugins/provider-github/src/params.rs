//! Command parameters, with CircleCI's semantics: a command declares `parameters`, an invocation
//! (`- setup_db: { name: test }`) gives values, and `<< parameters.name >>` in the command's steps
//! becomes the given value or the default.
use anyhow::{Context, Result, bail};
use cigen::plugin::protocol::CommandDefinition;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

/// The value of every parameter a command declares, for one invocation.
pub(crate) fn resolve(
    command_name: &str,
    command: &CommandDefinition,
    given: &Mapping,
) -> Result<BTreeMap<String, Value>> {
    for key in given.keys() {
        let name = key.as_str().unwrap_or_default();
        if !command.parameters.contains_key(name) {
            let declared: Vec<&str> = command.parameters.keys().map(String::as_str).collect();
            bail!(
                "command '{command_name}' has no parameter '{name}' (it declares: {})",
                if declared.is_empty() {
                    "none".to_string()
                } else {
                    declared.join(", ")
                }
            );
        }
    }

    let mut values = BTreeMap::new();
    for (name, parameter) in &command.parameters {
        if parameter.r#type == "steps" {
            bail!(
                "command '{command_name}' has a `steps` parameter ('{name}'), which the GitHub provider can't inline yet"
            );
        }
        let value = match given.get(name.as_str()) {
            Some(value) => value.clone(),
            None if !parameter.default_yaml.is_empty() => {
                serde_yaml::from_str(&parameter.default_yaml).with_context(|| {
                    format!("command '{command_name}': default of parameter '{name}'")
                })?
            }
            None => bail!(
                "command '{command_name}' needs a value for parameter '{name}', which has no default. Write `- {command_name}: {{ {name}: ... }}`."
            ),
        };
        if let Some(Value::Sequence(allowed)) = parameter
            .extra
            .get("enum")
            .map(|yaml| serde_yaml::from_str::<Value>(yaml).unwrap_or(Value::Null))
            && !allowed.contains(&value)
        {
            bail!("command '{command_name}': parameter '{name}' must be one of {allowed:?}");
        }
        if matches!(value, Value::Sequence(_) | Value::Mapping(_)) {
            bail!(
                "command '{command_name}': parameter '{name}' must be a string, number or boolean"
            );
        }
        values.insert(name.clone(), value);
    }
    Ok(values)
}

/// Replaces `<< parameters.name >>` in every string of a rendered step. A string that is only a
/// placeholder takes the value itself, so `true` stays a boolean. Any other `<< parameters.x >>`
/// or `<< pipeline.x >>` left over is an error: GitHub would run it as literal text.
pub(crate) fn substitute(value: &mut Value, params: &BTreeMap<String, Value>) -> Result<()> {
    match value {
        Value::String(text) => {
            if let Some(name) = whole_placeholder(text)
                && let Some(param) = params.get(name)
            {
                *value = param.clone();
                return Ok(());
            }
            *text = substitute_text(text, params)?;
        }
        Value::Sequence(items) => {
            for item in items {
                substitute(item, params)?;
            }
        }
        Value::Mapping(mapping) => {
            for (_, item) in mapping.iter_mut() {
                substitute(item, params)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn whole_placeholder(text: &str) -> Option<&str> {
    let inner = text.trim().strip_prefix("<<")?.strip_suffix(">>")?.trim();
    let name = inner.strip_prefix("parameters.")?;
    is_name(name).then_some(name)
}

fn substitute_text(text: &str, params: &BTreeMap<String, Value>) -> Result<String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("<<") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let reference = after
            .find(">>")
            .map(|end| (after[..end].trim(), end))
            .filter(|(inner, _)| {
                inner.starts_with("parameters.") || inner.starts_with("pipeline.")
            });
        match reference {
            Some((inner, end)) => {
                let name = inner
                    .strip_prefix("parameters.")
                    .filter(|name| is_name(name));
                match name.and_then(|name| params.get(name)) {
                    Some(param) => out.push_str(&scalar_text(param)),
                    None => bail!(
                        "`<< {inner} >>` has no value here: a command can only use its own declared parameters on GitHub"
                    ),
                }
                rest = &after[end + 2..];
            }
            // A heredoc (`<<EOF`) or other shell text, not a reference.
            None => {
                out.push_str("<<");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    Ok(out)
}

fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cigen::plugin::protocol::CommandParameter;

    fn command(params: &[(&str, &str, &str)]) -> CommandDefinition {
        CommandDefinition {
            parameters: params
                .iter()
                .map(|(name, kind, default)| {
                    (
                        name.to_string(),
                        CommandParameter {
                            r#type: kind.to_string(),
                            default_yaml: default.to_string(),
                            ..Default::default()
                        },
                    )
                })
                .collect(),
            ..Default::default()
        }
    }

    fn given(yaml: &str) -> Mapping {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn given_values_and_defaults_fill_placeholders() {
        let cmd = command(&[("db", "string", ""), ("verbose", "boolean", "false")]);
        let params = resolve("setup_db", &cmd, &given("db: test")).unwrap();
        let mut step: Value = serde_yaml::from_str(
            "run: createdb << parameters.db >> <<EOF\ncontinue-on-error: << parameters.verbose >>\n",
        )
        .unwrap();
        substitute(&mut step, &params).unwrap();
        assert_eq!(
            serde_yaml::to_string(&step).unwrap(),
            "run: createdb test <<EOF\ncontinue-on-error: false\n"
        );
    }

    #[test]
    fn missing_unknown_and_undeclared_parameters_are_errors() {
        let cmd = command(&[("db", "string", "")]);
        let error = resolve("setup_db", &cmd, &Mapping::new()).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("needs a value for parameter 'db'")
        );

        let error = resolve("setup_db", &cmd, &given("db: a\nuser: b")).unwrap_err();
        assert!(error.to_string().contains("has no parameter 'user'"));

        let mut step = Value::String("echo << parameters.user >>".into());
        let error = substitute(&mut step, &BTreeMap::new()).unwrap_err();
        assert!(error.to_string().contains("<< parameters.user >>"));

        let mut step = Value::String("echo << pipeline.git.branch >>".into());
        assert!(substitute(&mut step, &BTreeMap::new()).is_err());
    }

    #[test]
    fn steps_parameters_are_not_supported() {
        let cmd = command(&[("then", "steps", "")]);
        let error = resolve("wrap", &cmd, &Mapping::new()).unwrap_err();
        assert!(error.to_string().contains("`steps` parameter"));
    }
}
