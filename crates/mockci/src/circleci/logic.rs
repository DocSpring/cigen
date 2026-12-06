//! CircleCI's logic statements, as a workflow's `when` takes them, after `<< ... >>` values are
//! substituted: `and`, `or`, `not`, `equal` and `matches` (CircleCI's configuration reference,
//! "Logic statements"). False, null, 0, NaN, the empty string and a statement with no arguments
//! are false; anything else is true. A substituted boolean parameter arrives as the string
//! `true` or `false`, and counts as that boolean.

use anyhow::{Context, Result, bail};
use serde_yaml::Value as Yaml;

pub fn evaluate(statement: &Yaml) -> Result<bool> {
    let Yaml::Mapping(map) = statement else {
        return Ok(truthy(statement));
    };
    if map.len() != 1 {
        bail!("a logic statement has one key, found {map:?}");
    }
    let (key, argument) = map.iter().next().expect("one key");
    let key = key
        .as_str()
        .context("a logic statement's key is a string")?;
    let arguments = |what: &str| -> Result<&Vec<Yaml>> {
        match argument {
            Yaml::Sequence(items) => Ok(items),
            other => bail!("`{what}` takes a list, found {other:?}"),
        }
    };
    match key {
        "and" => {
            let items = arguments("and")?;
            if items.is_empty() {
                return Ok(false);
            }
            for item in items {
                if !evaluate(item)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        "or" => {
            for item in arguments("or")? {
                if evaluate(item)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        "not" => Ok(!evaluate(argument)?),
        "equal" => {
            let items = arguments("equal")?;
            let Some((first, rest)) = items.split_first() else {
                return Ok(false);
            };
            let first = comparable(first)?;
            for item in rest {
                if comparable(item)? != first {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        "matches" => {
            let Yaml::Mapping(body) = argument else {
                bail!("`matches` takes `pattern` and `value`, found {argument:?}");
            };
            let field = |name: &str| -> Result<String> {
                match body.get(name) {
                    Some(Yaml::String(text)) => Ok(text.clone()),
                    Some(other) => bail!("`matches`'s `{name}` is a string, found {other:?}"),
                    None => bail!("`matches` needs `{name}`"),
                }
            };
            if body.len() != 2 {
                bail!("`matches` takes only `pattern` and `value`, found {body:?}");
            }
            // CircleCI matches with Java's `Pattern.matches`: the whole value.
            let pattern = field("pattern")?;
            let regex = regex::Regex::new(&format!("^(?:{pattern})$"))
                .with_context(|| format!("`matches` pattern `{pattern}`"))?;
            Ok(regex.is_match(&field("value")?))
        }
        other => bail!("mockci doesn't model the logic statement `{other}`"),
    }
}

fn truthy(value: &Yaml) -> bool {
    match value {
        Yaml::Null => false,
        Yaml::Bool(b) => *b,
        Yaml::Number(n) => n.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Yaml::String(s) => !(s.is_empty() || s == "false"),
        Yaml::Sequence(_) | Yaml::Mapping(_) | Yaml::Tagged(_) => true,
    }
}

/// A scalar as `equal` compares it: a substituted boolean (`"true"`) equals the boolean.
fn comparable(value: &Yaml) -> Result<String> {
    Ok(match value {
        Yaml::Null => "null".into(),
        Yaml::Bool(b) => b.to_string(),
        Yaml::Number(n) => n.to_string(),
        Yaml::String(s) => s.clone(),
        other => bail!("mockci compares only scalars in `equal`, found {other:?}"),
    })
}

#[cfg(test)]
mod tests {
    use super::evaluate;

    fn eval(text: &str) -> bool {
        evaluate(&serde_yaml::from_str(text).unwrap()).unwrap()
    }

    #[test]
    fn literals_follow_circlecis_truthiness() {
        for falsy in [
            "false",
            "null",
            "0",
            "''",
            "'false'",
            "{and: []}",
            "{or: []}",
        ] {
            assert!(!eval(falsy), "{falsy}");
        }
        for truthy in ["true", "1", "x", "'true'", "{not: false}"] {
            assert!(eval(truthy), "{truthy}");
        }
    }

    #[test]
    fn and_or_not_combine() {
        assert!(eval("{and: [true, {or: [false, x]}, {not: ''}]}"));
        assert!(!eval("{and: [true, {or: [false, '']}]}"));
    }

    #[test]
    fn equal_compares_every_value() {
        assert!(eval("{equal: [main, main]}"));
        assert!(!eval("{equal: [main, feature]}"));
        assert!(
            eval("{equal: [true, 'true']}"),
            "a substituted boolean parameter"
        );
        assert!(!eval("{equal: [a, a, b]}"));
    }

    #[test]
    fn matches_the_whole_value() {
        assert!(eval(
            "{matches: {pattern: '^release/.*$', value: release/1}}"
        ));
        assert!(eval("{matches: {pattern: 'main', value: main}}"));
        assert!(!eval("{matches: {pattern: 'main', value: mainline}}"));
        assert!(eval("{matches: {pattern: '^(?s:.*)$', value: ''}}"));
    }

    #[test]
    fn what_mockci_doesnt_model_is_an_error() {
        for text in [
            "{unless: true}",
            "{and: true}",
            "{matches: {pattern: a}}",
            "{equal: [[a], a]}",
            "{and: [], or: []}",
        ] {
            assert!(
                evaluate(&serde_yaml::from_str(text).unwrap()).is_err(),
                "{text}"
            );
        }
    }
}
