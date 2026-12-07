//! Job templates (`templates:`, or `.cigen/templates/<name>.yml`): settings several jobs share,
//! which a job takes with `extends: [<name>, ...]`. Each job is merged before it's read, so it's
//! checked, hashed and generated as if it had written every setting itself: changing a template
//! reruns exactly the jobs that extend it.
//!
//! The templates merge in order, then the job's own settings on top. One level only: a template
//! can't extend another.
//!
//! - **Maps** (`env`, `github`, `circleci`, `checkout`) merge by key; a later value replaces an
//!   earlier one whole.
//! - **Plain values** (`image`, `runner_platform`, `always_run`, `skip`) are replaced.
//! - **Lists that only add** (`inputs`, `services`, `after`) are joined, never replaced:
//!   dropping a template's input would let a job skip when a file it depends on changed.
//! - **Lists whose order or entries matter** (`modules`, `artifacts`) may be set in one place
//!   only: there's no merge that's right for both.
//!
//! `needs`, `matrix` and `steps` stay in each job, and a template naming them is an error.

use super::code::ErrorCode;
use super::error::ConfigError;
use super::layout::Document;
use crate::schema::{Job, Replaced, TemplateOrigin};
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

mod merge;

pub const MAP_KEYS: &[&str] = &["env", "github", "circleci", "checkout"];
pub const SCALAR_KEYS: &[&str] = &["image", "runner_platform", "always_run", "skip"];
pub const JOINED_KEYS: &[&str] = &["inputs", "services", "after"];
pub const ONE_PLACE_KEYS: &[&str] = &["modules", "artifacts"];
/// Job keys a template can't hold.
pub const JOB_ONLY_KEYS: &[&str] = &["needs", "matrix", "steps", "run_if_flag", "extends"];

/// The code of the warning about a template no job extends.
pub const UNUSED_WARNING_CODE: &str = "unused_template";

/// The config's templates, each checked.
#[derive(Default)]
pub struct Templates {
    by_name: BTreeMap<String, Mapping>,
}

impl Templates {
    /// Reads the top-level `templates:` mapping. A template with errors is reported and kept
    /// out, so a job that extends it reports only that it can't.
    pub fn read(value: Option<Value>, document: &Document, errors: &mut Vec<ConfigError>) -> Self {
        let mut templates = Self::default();
        let mapping = match value {
            None | Some(Value::Null) => return templates,
            Some(Value::Mapping(mapping)) => mapping,
            Some(_) => {
                errors.push(error(
                    document,
                    &["templates"],
                    "`templates` must map each template's name to its settings",
                ));
                return templates;
            }
        };
        for (name, value) in mapping {
            let Some(name) = name.as_str().map(str::to_string) else {
                errors.push(error(
                    document,
                    &["templates"],
                    "a template's name must be a string",
                ));
                continue;
            };
            let at = ["templates", name.as_str()];
            let found = check(&name, &value, document, &at);
            if found.is_empty() {
                if let Value::Mapping(mapping) = value {
                    templates.by_name.insert(name, mapping);
                }
            } else {
                errors.extend(found);
            }
        }
        templates
    }

    pub fn names(&self) -> impl Iterator<Item = &String> {
        self.by_name.keys()
    }

    /// The job at `at` with its templates merged in, and where each setting they touched came
    /// from. A job without `extends` comes back as it is.
    pub fn apply(
        &self,
        job: Value,
        document: &Document,
        at: &[&str],
    ) -> Result<(Value, Vec<TemplateOrigin>), Vec<ConfigError>> {
        let Value::Mapping(own) = job else {
            return Ok((job, Vec::new()));
        };
        let Some(extends) = own.get("extends") else {
            return Ok((Value::Mapping(own), Vec::new()));
        };
        let mut key = at.to_vec();
        key.push("extends");
        let names = self.extended(extends, document, &key)?;
        let layers: Vec<(String, &Mapping)> = names
            .iter()
            .map(|name| (format!("template {name}"), &self.by_name[name]))
            .collect();
        merge::merge(&layers, own, document, at)
    }

    /// The template names `extends` lists, each defined and listed once.
    fn extended(
        &self,
        extends: &Value,
        document: &Document,
        at: &[&str],
    ) -> Result<Vec<String>, Vec<ConfigError>> {
        let names: Vec<String> = match extends {
            Value::String(name) => vec![name.clone()],
            Value::Sequence(items) => items
                .iter()
                .map(|item| item.as_str().map(str::to_string))
                .collect::<Option<_>>()
                .ok_or_else(|| vec![error(document, at, "`extends` lists template names: text")])?,
            _ => {
                return Err(vec![error(
                    document,
                    at,
                    "`extends` takes a template name or a list of them",
                )]);
            }
        };
        let mut errors = Vec::new();
        if names.is_empty() {
            errors.push(
                error(document, at, "`extends: []` names no template")
                    .suggest("Name the templates the job takes, or remove `extends`."),
            );
        }
        let mut seen = BTreeSet::new();
        for name in &names {
            if !seen.insert(name) {
                errors.push(error(
                    document,
                    at,
                    format!("`extends` names template `{name}` twice"),
                ));
            } else if !self.by_name.contains_key(name) {
                let known: Vec<&str> = self.by_name.keys().map(String::as_str).collect();
                errors.push(
                    error(document, at, format!("`extends` names template `{name}`, which `templates` doesn't define (or defines with errors)"))
                        .suggest(if known.is_empty() {
                            "Define it under the top-level `templates:`, or in `.cigen/templates/<name>.yml`.".to_string()
                        } else {
                            format!("Templates: {}.", known.join(", "))
                        }),
                );
            }
        }
        if errors.is_empty() {
            Ok(names)
        } else {
            Err(errors)
        }
    }
}

/// The problems with template `name`: not a mapping, empty, a key a template can't hold, or a
/// value a job couldn't take (it's read as a job, so the error names the template's file).
fn check(name: &str, value: &Value, document: &Document, at: &[&str]) -> Vec<ConfigError> {
    let Value::Mapping(mapping) = value else {
        return vec![error(
            document,
            at,
            format!("template `{name}` must be a mapping of job settings"),
        )];
    };
    if mapping.is_empty() {
        return vec![
            error(document, at, format!("template `{name}` is empty"))
                .suggest("Give it the settings its jobs share, or remove it."),
        ];
    }
    let mut errors = Vec::new();
    for key in mapping.keys() {
        let Some(key) = key.as_str() else {
            errors.push(error(
                document,
                at,
                format!("template `{name}` has a key that isn't text"),
            ));
            continue;
        };
        let mut path = at.to_vec();
        path.push(key);
        if JOB_ONLY_KEYS.contains(&key) {
            let why = if key == "extends" {
                "templates don't extend templates (one level only): list both in the job's `extends`"
            } else {
                "it stays in each job, so a template can't share it"
            };
            errors.push(error(
                document,
                &path,
                format!("template `{name}` has `{key}`: {why}"),
            ));
        } else if ![MAP_KEYS, SCALAR_KEYS, JOINED_KEYS, ONE_PLACE_KEYS]
            .concat()
            .contains(&key)
        {
            errors.push(
                error(document, &path, format!("template `{name}` has `{key}`, which isn't a job setting a template can share"))
                    .suggest(format!(
                        "A template can hold {}.",
                        [MAP_KEYS, SCALAR_KEYS, JOINED_KEYS, ONE_PLACE_KEYS].concat().join(", ")
                    )),
            );
        }
    }
    if errors.is_empty() {
        errors.extend(check_values(name, mapping, document, at));
    }
    errors
}

/// Each setting read as a job would read it, one at a time, so an error names the setting.
fn check_values(
    name: &str,
    mapping: &Mapping,
    document: &Document,
    at: &[&str],
) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (key, value) in mapping {
        let Some(key) = key.as_str() else { continue };
        let mut path = at.to_vec();
        path.push(key);
        let one = Mapping::from_iter([(Value::from(key), value.clone())]);
        if let Err(found) = super::parse::parse::<Job>(Value::Mapping(one), document, at) {
            errors.extend(found.into_iter().map(|mut error| {
                error.code = ErrorCode::InvalidTemplate;
                error.message = format!("template `{name}`'s `{key}`: {}", error.message);
                if error.path.len() <= at.len() {
                    error = error.at(&path);
                }
                error
            }));
        }
    }
    errors
}

fn error(document: &Document, at: &[&str], message: impl Into<String>) -> ConfigError {
    document.error_at(ErrorCode::InvalidTemplate, at, message)
}

/// A setting's value as compact JSON, for `cigen explain`.
pub(crate) fn show(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| format!("{value:?}"))
}

/// A record that `from` set `key` to `value`, replacing `replaced` if anything.
pub(crate) fn origin(
    key: String,
    value: &Value,
    from: &str,
    replaced: Option<(&Value, &str)>,
) -> TemplateOrigin {
    TemplateOrigin {
        key,
        value: show(value),
        from: from.to_string(),
        replaced: replaced.map(|(value, from)| Replaced {
            value: show(value),
            from: from.to_string(),
        }),
    }
}

/// A warning for each template no job extends.
pub fn unused(templates: &Templates, extended: &BTreeSet<String>) -> Vec<String> {
    templates
        .names()
        .filter(|name| !extended.contains(*name))
        .map(|name| format!("template `{name}` isn't extended by any job: remove it, or add it to a job's `extends`"))
        .collect()
}
