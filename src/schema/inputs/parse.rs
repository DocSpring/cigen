//! Reading `inputs` (or an input group) by hand, so an error can name the key or the type
//! that's wrong.

use super::{CommandInput, InputList};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};

/// What the YAML holds, before the mapping's keys are checked by hand, so an error can name the
/// key or the type that's wrong.
#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    One(String),
    Many(Vec<serde_yaml::Value>),
    Mapping(serde_yaml::Mapping),
}

const FORMS: &str = "inputs are a glob, a list of globs, `@group` references and command \
                     inputs (`{ command: ... }`), or `{ include: [...], exclude: [...] }`";

impl<'de> Deserialize<'de> for InputList {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let written =
            Option::<Written>::deserialize(deserializer).map_err(|_| D::Error::custom(FORMS))?;
        match written {
            None => Ok(Self::default()),
            Some(Written::One(value)) => Ok(vec![value].into()),
            Some(Written::Many(values)) => {
                let mut list = Self::default();
                entries("inputs", &values, &mut list).map_err(D::Error::custom)?;
                Ok(list)
            }
            // One command input on its own: `inputs: { command: ... }`.
            Some(Written::Mapping(mapping)) if mapping.contains_key("command") => {
                let command = CommandInput::from_mapping(&mapping).map_err(D::Error::custom)?;
                let mut list = Self::default();
                list.push_command(command);
                Ok(list)
            }
            Some(Written::Mapping(mapping)) => {
                let list = Self::from_mapping(&mapping).map_err(D::Error::custom)?;
                list.check().map_err(D::Error::custom)?;
                Ok(list)
            }
        }
    }
}

impl InputList {
    /// Adds a command input, and the globs it `reads` as file inputs: a change to them reruns
    /// the job whatever the command prints.
    fn push_command(&mut self, command: CommandInput) {
        for glob in &command.reads {
            if !self.include.contains(glob) {
                self.include.push(glob.clone());
            }
        }
        self.commands.push(command);
    }

    /// Reads `{ include, exclude }`, naming an unknown key or a value of the wrong type.
    fn from_mapping(mapping: &serde_yaml::Mapping) -> Result<Self, String> {
        let mut list = Self::default();
        let mut exclude = None;
        for (key, value) in mapping {
            match key.as_str() {
                Some("include") => match value {
                    serde_yaml::Value::Sequence(items) => entries("include", items, &mut list)?,
                    other => list.include = globs("include", other)?,
                },
                // `exclude:` with no value has always meant no excludes.
                Some("exclude") if value.is_null() => {}
                Some("exclude") => exclude = Some(globs("exclude", value)?),
                _ => {
                    let key = show(key);
                    return Err(format!(
                        "`{key}` isn't a key here: the mapping takes `include` and `exclude`"
                    ));
                }
            }
        }
        if exclude.as_ref().is_some_and(Vec::is_empty) {
            return Err(
                "`exclude` is empty: give the globs to leave out, or remove it".to_string(),
            );
        }
        list.exclude = exclude.unwrap_or_default();
        Ok(list)
    }
}

/// `include` or `exclude`'s value: a list of strings. A lone string says to write it as a list.
fn globs(key: &str, value: &serde_yaml::Value) -> Result<Vec<String>, String> {
    use serde_yaml::Value;
    match value {
        Value::Null => Ok(Vec::new()),
        Value::String(one) => Err(format!(
            "`{key}` takes a list of globs, not one string: write `{key}: ['{one}']`"
        )),
        Value::Sequence(items) => items
            .iter()
            .map(|item| match item {
                Value::String(glob) => Ok(glob.clone()),
                other => Err(format!(
                    "`{key}` takes a list of globs, and `{}` isn't one: quote it",
                    show(other)
                )),
            })
            .collect(),
        other => Err(format!(
            "`{key}` takes a list of globs, not `{}`",
            show(other)
        )),
    }
}

/// The entries of a list (`inputs` or `include`): globs, `@group` references, and command
/// inputs written as mappings.
fn entries(key: &str, items: &[serde_yaml::Value], list: &mut InputList) -> Result<(), String> {
    use serde_yaml::Value;
    for item in items {
        match item {
            Value::String(glob) => list.include.push(glob.clone()),
            Value::Mapping(mapping) => list.push_command(CommandInput::from_mapping(mapping)?),
            other => {
                return Err(format!(
                    "`{key}` takes globs, `@group` references and command inputs \
                     (`{{ command: ... }}`), and `{}` isn't one: quote it",
                    show(other)
                ));
            }
        }
    }
    Ok(())
}

/// A YAML value as one line of text, for an error message.
pub(super) fn show(value: &serde_yaml::Value) -> String {
    serde_yaml::to_string(value)
        .unwrap_or_default()
        .trim()
        .replace('\n', " ")
}

impl InputList {
    /// The mapping form's rules: an include to remove files from, and excludes that are globs
    /// and differ from every include.
    fn check(&self) -> Result<(), String> {
        if self.include.is_empty() && self.commands.is_empty() {
            return Err(
                "`include` is empty: give the globs the job reads (`include: ['**']` for every \
                 file), then what to `exclude` from them"
                    .to_string(),
            );
        }
        for pattern in &self.exclude {
            if pattern.starts_with('@') {
                return Err(format!(
                    "`exclude` takes globs, not input groups (`{pattern}`): list the group's \
                     globs, or leave the group out of `include`"
                ));
            }
            if let Some(rest) = pattern.strip_prefix('!') {
                return Err(format!(
                    "`{pattern}` in `exclude` starts with `!`: an exclude is already a removal, \
                     so write `{rest}`"
                ));
            }
            if self.include.contains(pattern) {
                return Err(format!(
                    "`{pattern}` is in both `include` and `exclude`, so it adds nothing: remove \
                     it from both"
                ));
            }
            crate::pathspec::check_separators(pattern).map_err(|error| error.to_string())?;
            if pattern.trim().is_empty() {
                return Err("an `exclude` entry is empty".to_string());
            }
        }
        Ok(())
    }
}
