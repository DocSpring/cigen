//! A cigen command's parameters: `<< parameters.x >>` is put in before the shell runs, from the
//! call's value or the parameter's default. Where every value a parameter can take is a plain
//! word (which adds no shell syntax), the command's text is read once with each, as a matrix
//! value is (`super::matrix`), and the files named by any of them count.

use super::matrix::{plain, substituted};
use crate::schema::CommandDefinition;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// A parameter template not escaped as `\<<`, as `guard::normalize` finds it.
static PARAMETER: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?P<pre>^|[^\\])<<\s*parameters\.(?P<key>[A-Za-z0-9_-]+)\s*>>")
        .expect("a valid regex")
});

/// The values each parameter of the command `name` may take: its default and the value each
/// call in `steps` gives it, for the parameters whose every such value is a plain word. A
/// parameter with no default and no call giving it, or a call holding a value cigen can't read
/// as a word (another template, an expression), isn't in the result.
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
            match value.ok().as_ref().and_then(plain) {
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

/// `text` once for each combination of the values `values` gives the parameters it names, or
/// None when it names none, or one whose values aren't known (the template stays, and the
/// grammar refuses it).
pub(super) fn instances(
    text: &str,
    values: &BTreeMap<String, BTreeSet<String>>,
) -> Option<Vec<String>> {
    substituted(text, &PARAMETER, values)
}

#[cfg(test)]
mod tests {
    use super::{instances, values};
    use crate::schema::CommandDefinition;
    use serde_json::json;

    fn command(yaml: &str) -> CommandDefinition {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn a_parameter_takes_its_default_and_each_calls_value() {
        let check = command(
            "parameters: {file: {default: tools/a.sh}, bare: {}, odd: {default: x}}\nsteps: []",
        );
        let steps = [json!([
            {"check": {"file": "tools/b.sh", "odd": "a; cd .."}},
            "check",
            {"other": {"file": "tools/c.sh"}},
        ])];
        let values = values("check", &check, &steps);
        assert_eq!(values.keys().collect::<Vec<_>>(), ["file"], "{values:?}");
        let mut texts = instances("sh << parameters.file >>", &values).unwrap();
        texts.sort();
        assert_eq!(texts, ["sh tools/a.sh", "sh tools/b.sh"]);
        assert_eq!(instances("sh \\<< parameters.file >>", &values), None);
        assert_eq!(instances("sh << parameters.bare >>", &values), None);
        assert_eq!(instances("sh << parameters.odd >>", &values), None);
    }
}
