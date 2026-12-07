//! A list of inputs: a job's `inputs` or an input group. Either a glob, a list of globs and
//! `@group` references, or a mapping `{ include: [...], exclude: [...] }` (#346). A list's files
//! are its includes' files minus its excludes' files; an exclude never re-includes, and it
//! applies to everything its list declares, groups included. Excludes touch only declared
//! globs: files a job derives (steps, modules, lockfiles) stay inputs.

use schemars::JsonSchema;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InputList {
    /// Globs and `@group` references.
    pub include: Vec<String>,
    /// Globs whose files are left out of what `include` matches.
    pub exclude: Vec<String>,
}

/// An exclude that applies to a glob, and the list it was written in: `@<group>`, or `inputs`
/// for the job's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Excluding {
    pub pattern: String,
    pub from: String,
}

/// A glob an input group stands for, with the excludes that apply to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupGlob {
    pub pattern: String,
    pub excludes: Vec<Excluding>,
}

impl InputList {
    pub fn is_empty(&self) -> bool {
        self.include.is_empty() && self.exclude.is_empty()
    }
}

impl std::ops::Deref for InputList {
    type Target = [String];

    /// The includes: what code that predates excludes reads (`@group` references, globs).
    fn deref(&self) -> &[String] {
        &self.include
    }
}

impl From<Vec<String>> for InputList {
    fn from(include: Vec<String>) -> Self {
        Self {
            include,
            exclude: Vec::new(),
        }
    }
}

// The forms `inputs` takes, for the JSON schema (deserializing is by hand, below).
/// A glob, a list of globs and `@group` references, or a mapping of `include` and `exclude`.
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum InputListForms {
    Glob(String),
    Globs(Vec<String>),
    IncludeExclude(IncludeExclude),
}

/// `{ include: [...], exclude: [...] }`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct IncludeExclude {
    /// Globs and `@group` references, as in the list form.
    include: Vec<String>,
    /// Globs whose files are left out of what `include` matches. They never remove a file the
    /// job's steps name or a module adds. An exclude is your promise that the job doesn't read
    /// those files at run time.
    #[serde(default)]
    exclude: Option<Vec<String>>,
}

impl JsonSchema for InputList {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "InputList".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        InputListForms::json_schema(generator)
    }
}

/// What the YAML holds, before the mapping's keys are checked by hand, so an error can name the
/// key or the type that's wrong.
#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    One(String),
    Many(Vec<String>),
    Mapping(serde_yaml::Mapping),
}

const FORMS: &str = "inputs are a glob, a list of globs and `@group` references, or \
                     `{ include: [...], exclude: [...] }`";

impl<'de> Deserialize<'de> for InputList {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let written =
            Option::<Written>::deserialize(deserializer).map_err(|_| D::Error::custom(FORMS))?;
        match written {
            None => Ok(Self::default()),
            Some(Written::One(value)) => Ok(vec![value].into()),
            Some(Written::Many(values)) => Ok(values.into()),
            Some(Written::Mapping(mapping)) => {
                let list = Self::from_mapping(&mapping).map_err(D::Error::custom)?;
                list.check().map_err(D::Error::custom)?;
                Ok(list)
            }
        }
    }
}

impl InputList {
    /// Reads `{ include, exclude }`, naming an unknown key or a value of the wrong type.
    fn from_mapping(mapping: &serde_yaml::Mapping) -> Result<Self, String> {
        let mut list = Self::default();
        let mut exclude = None;
        for (key, value) in mapping {
            match key.as_str() {
                Some("include") => list.include = globs("include", value)?,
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

/// A YAML value as one line of text, for an error message.
fn show(value: &serde_yaml::Value) -> String {
    serde_yaml::to_string(value)
        .unwrap_or_default()
        .trim()
        .replace('\n', " ")
}

impl InputList {
    /// The mapping form's rules: an include to remove files from, and excludes that are globs
    /// and differ from every include.
    fn check(&self) -> Result<(), String> {
        if self.include.is_empty() {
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

/// With no exclude, the list form, as `inputs` was always written: a job's definition is part
/// of its hash, so moving to the mapping form with no exclude changes no hash.
impl Serialize for InputList {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.exclude.is_empty() {
            return self.include.serialize(serializer);
        }
        #[derive(Serialize)]
        struct Both<'a> {
            include: &'a [String],
            exclude: &'a [String],
        }
        Both {
            include: &self.include,
            exclude: &self.exclude,
        }
        .serialize(serializer)
    }
}

impl<'a> IntoIterator for &'a InputList {
    type Item = &'a String;
    type IntoIter = std::slice::Iter<'a, String>;

    /// The includes, as [`Deref`](std::ops::Deref) gives them.
    fn into_iter(self) -> Self::IntoIter {
        self.include.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::InputList;

    /// A job's definition is part of its hash, so the list form must serialize exactly as the
    /// `Vec<String>` it replaced, byte for byte, whichever way it was written.
    #[test]
    fn without_an_exclude_it_serializes_as_the_old_list() {
        let old = vec!["src/**".to_string(), "@core".to_string()];
        let expected = serde_json::to_string(&old).unwrap();
        for written in ["['src/**', '@core']", "{ include: ['src/**', '@core'] }"] {
            let list: InputList = serde_yaml::from_str(written).unwrap();
            assert_eq!(serde_json::to_string(&list).unwrap(), expected, "{written}");
        }
        let one: InputList = serde_yaml::from_str("'src/**'").unwrap();
        assert_eq!(serde_json::to_string(&one).unwrap(), r#"["src/**"]"#);
        let both: InputList = serde_yaml::from_str("{ include: ['**'], exclude: [d/**] }").unwrap();
        assert_eq!(
            serde_json::to_string(&both).unwrap(),
            r#"{"include":["**"],"exclude":["d/**"]}"#
        );
    }
}
