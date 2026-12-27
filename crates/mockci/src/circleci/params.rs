//! `<< ... >>` substitution and command expansion: what CircleCI does to a config before any
//! step runs. A job's steps come out as a flat list of built-in steps.

use super::config::{CONTINUATION_ORB, Config, Parameter};
use crate::yaml::scalar;
use anyhow::{Context, Result, bail};
use serde_yaml::{Mapping, Value as Yaml};
use std::collections::BTreeMap;

/// Values `<< name >>` can refer to: `pipeline.parameters.x`, `pipeline.git.branch`,
/// `parameters.x` inside a command, and so on.
pub type Values = BTreeMap<String, String>;

/// Replaces every `<< name >>` in `text`. A name with no value is an error, as in CircleCI.
#[cfg(test)]
pub fn substitute(text: &str, values: &Values) -> Result<String> {
    substitute_as(text, values, false)
}

/// `substitute` for a value under `environment:`, where CircleCI sets an empty pipeline value
/// to `<nil>` (its pipeline values reference, read 4 December 2026).
pub fn substitute_env(text: &str, values: &Values) -> Result<String> {
    substitute_as(text, values, true)
}

fn substitute_as(text: &str, values: &Values, environment: bool) -> Result<String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("<<") {
        // `\<<` is CircleCI's escape: a literal `<<`, without the backslash.
        if let Some(before) = rest[..start].strip_suffix('\\') {
            out.push_str(before);
            out.push_str("<<");
            rest = &rest[start + 2..];
            continue;
        }
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let end = after
            .find(">>")
            .with_context(|| format!("unclosed `<<` in `{text}`"))?;
        let name = after[..end].trim();
        let value = values.get(name).with_context(|| {
            format!(
                "`<< {name} >>` has no value here (known: {})",
                values.keys().cloned().collect::<Vec<_>>().join(", ")
            )
        })?;
        if environment && value.is_empty() && name.starts_with("pipeline.") {
            out.push_str("<nil>");
        } else {
            out.push_str(value);
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

/// `substitute` over every string in a YAML value, keys included, and `substitute_env` under
/// an `environment` key.
pub fn substitute_yaml(value: &Yaml, values: &Values) -> Result<Yaml> {
    substitute_yaml_as(value, values, false)
}

fn substitute_yaml_as(value: &Yaml, values: &Values, environment: bool) -> Result<Yaml> {
    Ok(match value {
        Yaml::String(text) => Yaml::String(substitute_as(text, values, environment)?),
        Yaml::Sequence(items) => Yaml::Sequence(
            items
                .iter()
                .map(|item| substitute_yaml_as(item, values, environment))
                .collect::<Result<_>>()?,
        ),
        Yaml::Mapping(map) => Yaml::Mapping(
            map.iter()
                .map(|(k, v)| {
                    let inner = environment || k.as_str() == Some("environment");
                    Ok((
                        substitute_yaml_as(k, values, false)?,
                        substitute_yaml_as(v, values, inner)?,
                    ))
                })
                .collect::<Result<Mapping>>()?,
        ),
        other => other.clone(),
    })
}

/// The value a parameter takes: the one given, else its default. Checks the type and enum.
pub fn resolve(
    declared: &BTreeMap<String, Parameter>,
    given: &BTreeMap<String, Yaml>,
    what: &str,
) -> Result<BTreeMap<String, String>> {
    for name in given.keys() {
        if !declared.contains_key(name) {
            bail!("{what} has no parameter `{name}`");
        }
    }
    declared
        .iter()
        .map(|(name, parameter)| {
            let value = given
                .get(name)
                .or(parameter.default.as_ref())
                .with_context(|| format!("{what} needs a value for parameter `{name}`"))?;
            let ok = matches!(
                (parameter.kind.as_str(), value),
                ("boolean", Yaml::Bool(_))
                    | ("integer", Yaml::Number(_))
                    | ("string" | "enum", Yaml::String(_))
                    | ("string", Yaml::Number(_) | Yaml::Bool(_))
            );
            if !ok {
                bail!(
                    "{what}: parameter `{name}` is a {}, got {value:?}",
                    parameter.kind
                );
            }
            let text = scalar(value)?;
            if parameter.kind == "enum" && !parameter.allowed.contains(&text) {
                bail!("{what}: `{text}` isn't one of parameter `{name}`'s values");
            }
            Ok((name.clone(), text))
        })
        .collect()
}

/// A built-in step after expansion, still as YAML, with its kind.
#[derive(Debug, Clone)]
pub struct Expanded {
    pub kind: String,
    /// The step's settings (`{}` for a bare `checkout`, the command for a string `run`).
    pub body: Yaml,
}

const BUILT_IN: &[&str] = &[
    "checkout",
    "run",
    "restore_cache",
    "save_cache",
    "persist_to_workspace",
    "attach_workspace",
];
const MAX_DEPTH: usize = 16;

/// Expands `steps` (already substituted) into built-in steps, following commands.
pub fn expand(config: &Config, steps: &[Yaml], pipeline: &Values) -> Result<Vec<Expanded>> {
    let mut out = Vec::new();
    expand_into(config, steps, pipeline, 0, &mut out)?;
    Ok(out)
}

fn expand_into(
    config: &Config,
    steps: &[Yaml],
    pipeline: &Values,
    depth: usize,
    out: &mut Vec<Expanded>,
) -> Result<()> {
    if depth > MAX_DEPTH {
        bail!("commands nest more than {MAX_DEPTH} deep; is one calling itself?");
    }
    for step in steps {
        let (name, body) = match step {
            Yaml::String(name) => (name.clone(), Yaml::Null),
            Yaml::Mapping(single) if single.len() == 1 => {
                let (name, body) = single.iter().next().unwrap();
                (scalar(name)?, body.clone())
            }
            other => bail!("a step must be a name or a one-key mapping, found {other:?}"),
        };
        if BUILT_IN.contains(&name.as_str())
            || name == "continuation/continue"
            || name == "continuation/finish"
        {
            if name.starts_with("continuation/") && !config.has_continuation_orb {
                bail!("`{name}` needs `orbs: {{ continuation: {CONTINUATION_ORB}@<version> }}`");
            }
            out.push(Expanded { kind: name, body });
            continue;
        }
        if name == "when" || name == "unless" {
            let body = body
                .as_mapping()
                .context("`when` needs `condition` and `steps`")?;
            crate::yaml::check_keys(body, &["condition", "steps"], "conditional step")?;
            let condition = match body.get("condition") {
                Some(Yaml::Bool(b)) => *b,
                Some(Yaml::String(s)) if s == "true" || s == "false" => s == "true",
                // `equal: [a, b, ...]`: every value the same, compared as text once pipeline
                // values are filled in.
                Some(Yaml::Mapping(logic)) if logic.len() == 1 && logic.contains_key("equal") => {
                    let Some(Yaml::Sequence(values)) = logic.get("equal") else {
                        bail!("`equal` needs a list of values");
                    };
                    let texts: Vec<String> = values
                        .iter()
                        .map(|value| match value {
                            Yaml::String(text) => Ok(text.clone()),
                            Yaml::Bool(b) => Ok(b.to_string()),
                            Yaml::Number(n) => Ok(n.to_string()),
                            other => {
                                bail!("mockci compares only scalars in `equal`, found {other:?}")
                            }
                        })
                        .collect::<Result<_>>()?;
                    texts.windows(2).all(|pair| pair[0] == pair[1])
                }
                other => {
                    bail!("mockci models only boolean and `equal` `condition`s, found {other:?}")
                }
            };
            if condition == (name == "when") {
                let Some(Yaml::Sequence(inner)) = body.get("steps") else {
                    bail!("`{name}` needs `steps`");
                };
                expand_into(config, inner, pipeline, depth + 1, out)?;
            }
            continue;
        }
        let command = config.commands.get(&name).with_context(|| {
            format!("step `{name}` isn't a built-in step mockci models or a command in the config")
        })?;
        let given: BTreeMap<String, Yaml> = match &body {
            Yaml::Null => BTreeMap::new(),
            Yaml::Mapping(map) => map
                .iter()
                .map(|(k, v)| Ok((scalar(k)?, v.clone())))
                .collect::<Result<_>>()?,
            other => bail!("command `{name}` takes a mapping of parameters, found {other:?}"),
        };
        let mut values = pipeline.clone();
        for (key, value) in resolve(&command.parameters, &given, &format!("command `{name}`"))? {
            values.insert(format!("parameters.{key}"), value);
        }
        let inner = command
            .steps
            .iter()
            .map(|step| substitute_yaml(step, &values))
            .collect::<Result<Vec<_>>>()
            .with_context(|| format!("in command `{name}`"))?;
        expand_into(config, &inner, pipeline, depth + 1, out)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_pipeline_value_under_environment_is_nil() {
        let values = Values::from([
            ("pipeline.parameters.note".to_string(), String::new()),
            ("pipeline.parameters.suite".to_string(), "quick".to_string()),
        ]);
        let step: Yaml = serde_yaml::from_str(
            "run:\n  environment:\n    NOTE: << pipeline.parameters.note >>\n    SUITE: << pipeline.parameters.suite >>\n  command: echo '<< pipeline.parameters.note >>'\n",
        )
        .unwrap();
        let expected: Yaml = serde_yaml::from_str(
            "run:\n  environment:\n    NOTE: <nil>\n    SUITE: quick\n  command: echo ''\n",
        )
        .unwrap();
        assert_eq!(substitute_yaml(&step, &values).unwrap(), expected);
        assert_eq!(
            substitute_env("<< pipeline.parameters.note >>", &values).unwrap(),
            "<nil>"
        );
    }

    #[test]
    fn an_escaped_tag_stays_as_written_without_its_backslash() {
        let values = Values::from([("pipeline.git.branch".to_string(), "main".to_string())]);
        assert_eq!(
            substitute(
                r"a \<< pipeline.git.branch >> << pipeline.git.branch >> x >> y \<< z",
                &values
            )
            .unwrap(),
            "a << pipeline.git.branch >> main x >> y << z"
        );
    }

    #[test]
    fn substitutes_with_and_without_spaces_and_rejects_unknown_names() {
        let values = Values::from([("parameters.x".to_string(), "one".to_string())]);
        assert_eq!(
            substitute("a << parameters.x >> <<parameters.x>>", &values).unwrap(),
            "a one one"
        );
        let error = substitute("<< parameters.y >>", &values)
            .unwrap_err()
            .to_string();
        assert!(error.contains("parameters.y"), "{error}");
    }
}
