//! A cigen command's parameters: `<< parameters.x >>` is put in before the shell runs, from the
//! call's value or the parameter's default. Where every value a parameter can take is written
//! in the config (a literal of any length, or none), the command's text is read once with each,
//! as the text that will run, and the files named by any of them count.

use crate::schema::CommandDefinition;
use crate::templates::{self, Rules};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The values each parameter of the command `name` may take: its default and the value each
/// call in `steps` gives it, for the parameters whose every such value is a literal. A
/// parameter with no default and no call giving it, or a call holding a value that isn't a
/// literal (another template, a list), isn't in the result.
pub(super) fn values(
    name: &str,
    command: &CommandDefinition,
    steps: &[Value],
) -> BTreeMap<String, BTreeSet<String>> {
    let mut calls = Vec::new();
    for value in steps {
        calls_of(name, value, &mut calls);
    }
    let mut out = BTreeMap::new();
    'parameters: for (parameter, declared) in &command.parameters {
        let mut words = BTreeSet::new();
        let given = calls.iter().filter_map(|call| call.get(parameter));
        let default = declared.default.as_ref().map(serde_yaml::to_value);
        for value in given.map(serde_yaml::to_value).chain(default) {
            match value.ok().as_ref().and_then(literal) {
                Some(word) => words.insert(word),
                None => continue 'parameters,
            };
        }
        if !words.is_empty() {
            out.insert(parameter.clone(), words);
        }
    }
    out
}

/// A parameter's value as the text it puts in: a string, number or boolean written in the
/// config. cigen puts it in before any shell runs, so the step's text with it is the text that
/// runs, whatever it holds (several words, none, shell syntax), and is read as such. One that
/// holds a template of its own (`<< pipeline.x >>`, a caller's `<< parameters.y >>`) isn't a
/// literal: its value comes from somewhere this text doesn't show.
fn literal(value: &serde_yaml::Value) -> Option<String> {
    let text = match value {
        serde_yaml::Value::String(text) => text.clone(),
        serde_yaml::Value::Number(number) => number.to_string(),
        serde_yaml::Value::Bool(flag) => flag.to_string(),
        _ => return None,
    };
    (!text.contains("<<")).then_some(text)
}

/// Each call of `name` in `value`: the parameters a `name: {…}` key gives it.
fn calls_of<'a>(name: &str, value: &'a Value, out: &mut Vec<&'a serde_json::Map<String, Value>>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| calls_of(name, item, out)),
        Value::Object(map) => {
            for (key, item) in map {
                if key == name
                    && let Value::Object(given) = item
                {
                    out.push(given);
                }
                calls_of(name, item, out);
            }
        }
        _ => {}
    }
}

/// How a step's text reads with the command's parameters put in.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Filled {
    /// The text names no parameter: read it as it is.
    Untouched,
    /// It names a parameter whose values cigen doesn't know all of, or would be read more than
    /// [`MOST_COMBINATIONS`] times: read it as it is, and the template stays (the grammar
    /// reads it as a value it can't see).
    Unknown,
    /// The text once for each combination of the values of the parameters it names, filled by
    /// the provider's own pass ([`templates::fill`]), so each is the text that runs. A template
    /// CircleCI fills when the pipeline runs (`<< pipeline.x >>`) reads as a value cigen can't
    /// see. What's left is shell text, read as written.
    Texts(Vec<String>),
}

/// The most texts one step is read as.
const MOST_COMBINATIONS: usize = 64;

/// What the shell reads `text` as, with `values` put in under the provider's `rules`.
pub(super) fn instances(
    text: &str,
    values: &BTreeMap<String, BTreeSet<String>>,
    rules: Rules,
) -> Filled {
    let named = templates::named(text, rules);
    let mut parameters: BTreeSet<&str> = named
        .iter()
        .filter_map(|inner| inner.strip_prefix("parameters."))
        .collect();
    // CircleCI's section tags (`<<# parameters.x >>`, #812) around a boolean parameter.
    let sections: BTreeSet<&str> = match rules {
        Rules::CircleCi => templates::section_names(text).into_iter().collect(),
        Rules::GitHub => BTreeSet::new(),
    };
    parameters.extend(&sections);
    if parameters.is_empty() {
        return Filled::Untouched;
    }
    // The GitHub provider fills only a command's own parameters, and refuses any other template.
    if rules == Rules::GitHub && named.iter().any(|inner| !inner.starts_with("parameters.")) {
        return Filled::Unknown;
    }
    // A section's parameter is a boolean (`config::command_sections` refuses any other), so a
    // value cigen can't see (`<< pipeline.parameters.x >>`) is one of the two, and the text is
    // read under both.
    let both: BTreeSet<String> = ["false".to_string(), "true".to_string()].into();
    let mut combinations = vec![BTreeMap::new()];
    for name in parameters {
        let Some(options) = values
            .get(name)
            .or_else(|| sections.contains(name).then_some(&both))
        else {
            return Filled::Unknown;
        };
        combinations = combinations
            .into_iter()
            .flat_map(|chosen: BTreeMap<&str, &String>| {
                options.iter().map(move |value| {
                    let mut chosen = chosen.clone();
                    chosen.insert(name, value);
                    chosen
                })
            })
            .collect();
        if combinations.len() > MOST_COMBINATIONS {
            return Filled::Unknown;
        }
    }
    let mut texts = Vec::new();
    for chosen in &combinations {
        let rendered = if sections.is_empty() {
            text.to_string()
        } else {
            match templates::sections::render(text, |name| match chosen.get(name)?.as_str() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            }) {
                Ok(rendered) => rendered,
                // Refused when the config loads; read as written until then.
                Err(_) => return Filled::Unknown,
            }
        };
        texts.push(
            templates::fill(&rendered, rules, |inner| {
                Ok::<_, std::convert::Infallible>(match inner.strip_prefix("parameters.") {
                    Some(name) => chosen[name].clone(),
                    None => "${CIGEN_TEMPLATE}".to_string(),
                })
            })
            .unwrap_or_else(|never| match never {}),
        );
    }
    Filled::Texts(texts)
}

/// `text` with its CircleCI sections (#812) rendered once for each value their parameters may
/// take (`values`, or both booleans for one cigen can't see), and nothing else filled: `None`
/// when it has no section, or one that's refused when the config loads.
pub(super) fn sections_rendered(
    text: &str,
    values: &BTreeMap<String, BTreeSet<String>>,
) -> Option<Vec<String>> {
    let names: BTreeSet<&str> = templates::section_names(text).into_iter().collect();
    if names.is_empty() {
        return None;
    }
    let both: BTreeSet<String> = ["false".to_string(), "true".to_string()].into();
    let mut combinations = vec![BTreeMap::new()];
    for name in names {
        let options = values.get(name).unwrap_or(&both);
        combinations = combinations
            .into_iter()
            .flat_map(|chosen: BTreeMap<&str, &String>| {
                options.iter().map(move |value| {
                    let mut chosen = chosen.clone();
                    chosen.insert(name, value);
                    chosen
                })
            })
            .collect();
        if combinations.len() > MOST_COMBINATIONS {
            return None;
        }
    }
    combinations
        .iter()
        .map(|chosen| {
            templates::sections::render(text, |name| match chosen.get(name)?.as_str() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            })
            .ok()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Filled, instances, values};
    use crate::schema::CommandDefinition;
    use crate::templates::Rules;
    use serde_json::json;

    fn filled(
        text: &str,
        values: &std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
        rules: Rules,
    ) -> Vec<String> {
        match instances(text, values, rules) {
            Filled::Texts(texts) => texts,
            other => panic!("{text}: {other:?}"),
        }
    }

    fn command(yaml: &str) -> CommandDefinition {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn a_parameter_takes_its_default_and_each_calls_value() {
        let check = command(
            "parameters: {file: {default: tools/a.sh}, bare: {}, odd: {default: x}}\nsteps: []",
        );
        let steps = [json!([
            {"check": {"file": "tools/b.sh", "odd": "<< pipeline.parameters.x >>"}},
            "check",
            {"other": {"file": "tools/c.sh"}},
        ])];
        let values = values("check", &check, &steps);
        assert_eq!(values.keys().collect::<Vec<_>>(), ["file"], "{values:?}");
        let mut texts = filled("sh << parameters.file >>", &values, Rules::GitHub);
        texts.sort();
        assert_eq!(texts, ["sh tools/a.sh", "sh tools/b.sh"]);
        // CircleCI's escape starts no template; the GitHub provider fills one after a `\`.
        let escaped = "sh \\<< parameters.file >>";
        let circleci = instances(escaped, &values, Rules::CircleCi);
        assert_eq!(circleci, Filled::Untouched);
        let mut github = filled(escaped, &values, Rules::GitHub);
        github.sort();
        assert_eq!(github, ["sh \\tools/a.sh", "sh \\tools/b.sh"]);
        for unknown in ["sh << parameters.bare >>", "sh << parameters.odd >>"] {
            assert_eq!(instances(unknown, &values, Rules::GitHub), Filled::Unknown);
        }
        let pipeline = "sh << parameters.file >> << pipeline.git.branch >>";
        assert_eq!(instances(pipeline, &values, Rules::GitHub), Filled::Unknown);
        assert_eq!(
            filled(pipeline, &values, Rules::CircleCi),
            [
                "sh tools/a.sh ${CIGEN_TEMPLATE}",
                "sh tools/b.sh ${CIGEN_TEMPLATE}"
            ]
        );
    }

    /// A literal of several words, of none, or holding shell syntax is put in as it is.
    #[test]
    fn a_literal_of_any_length_is_put_in() {
        let deps = command("parameters: {extra: {default: ''}}\nsteps: []");
        let steps = [json!([
            "deps",
            {"deps": {"extra": "ffmpeg libpam-dev"}},
            {"deps": {"extra": "a; cd .."}},
        ])];
        let values = values("deps", &deps, &steps);
        let mut texts = filled(
            "install base << parameters.extra >>",
            &values,
            Rules::GitHub,
        );
        texts.sort();
        assert_eq!(
            texts,
            [
                "install base ",
                "install base a; cd ..",
                "install base ffmpeg libpam-dev"
            ]
        );
    }

    /// Each text is the provider's single pass: a value is never read again for templates.
    #[test]
    fn a_value_put_in_is_not_filled_again() {
        let deps = command("parameters: {a: {default: '<'}, s: {default: x}}\nsteps: []");
        let values = values("deps", &deps, &[json!(["deps"])]);
        let text = "cat << parameters.a >>< parameters.s >>";
        for rules in [Rules::GitHub, Rules::CircleCi] {
            assert_eq!(filled(text, &values, rules), ["cat << parameters.s >>"]);
        }
    }
}
