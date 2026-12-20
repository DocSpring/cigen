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
//! - **Plain values** (`toolchains`, `image`, `runner_platform`, `always_run`, `skip`) are replaced.
//! - **Lists that only add** (`inputs`, `services`, `after`) are joined, never replaced:
//!   dropping a template's input would let a job skip when a file it depends on changed.
//! - **Lists whose order or entries matter** (`modules`, `artifacts`) may be set in one place
//!   only: there's no merge that's right for both.
//!
//! `needs`, `matrix` and `steps` stay in each job, and a template naming them is an error.
//! `toolchains` from a template is checked against the job's steps (`config::narrow`).

use super::code::ErrorCode;
use super::error::ConfigError;
use super::layout::Document;
use crate::schema::{Job, Replaced, TemplateOrigin};
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

mod empty;
mod extended;
mod merge;

pub const MAP_KEYS: &[&str] = &["env", "github", "circleci", "checkout"];
pub const SCALAR_KEYS: &[&str] = &[
    "toolchains",
    "image",
    "runner_platform",
    "always_run",
    "skip",
    "after_all",
    "gates",
];
pub const JOINED_KEYS: &[&str] = &["inputs", "services", "after"];
pub const ONE_PLACE_KEYS: &[&str] = &["modules", "artifacts", "when_skipped"];
/// Job keys a template can't hold.
pub const JOB_ONLY_KEYS: &[&str] = &[
    "needs",
    "matrix",
    "steps",
    "run_if_flag",
    "triggers",
    "changed_from_main",
    "extends",
    "image_output",
];

/// The code of the warning about a template no job extends.
pub const UNUSED_WARNING_CODE: &str = "unused_template";

/// The config's templates, each checked.
#[derive(Default)]
pub struct Templates {
    by_name: BTreeMap<String, Mapping>,
    /// The templates defined with errors, which are reported where they're defined.
    refused: BTreeSet<String>,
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
                templates.refused.insert(name);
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
        let templated = if own.contains_key("extends") {
            empty::Templated::Extends
        } else {
            empty::Templated::No
        };
        // Reported with the job's other problems, not instead of them.
        let mut errors = empty::check(&own, document, at, ErrorCode::InvalidValue, templated);
        let Some(extends) = own.get("extends") else {
            return if errors.is_empty() {
                Ok((Value::Mapping(own), Vec::new()))
            } else {
                Err(errors)
            };
        };
        let mut key = at.to_vec();
        key.push("extends");
        let names = match self.extended(extends, document, &key) {
            Ok(names) => names,
            Err(found) => {
                errors.extend(found);
                return Err(errors);
            }
        };
        let layers: Vec<(String, &Mapping)> = names
            .iter()
            .map(|name| (format!("template {name}"), &self.by_name[name]))
            .collect();
        match merge::merge(&layers, own, document, at) {
            Ok(merged) if errors.is_empty() => Ok(merged),
            Ok(_) => Err(errors),
            Err(found) => {
                errors.extend(found);
                Err(errors)
            }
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
    errors.extend(empty::check(
        mapping,
        document,
        at,
        ErrorCode::InvalidTemplate,
        empty::Templated::Template,
    ));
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
        // A job reads it before the rest (`skip_false::take`), as here.
        if key == "skip" && value == &Value::Bool(false) {
            continue;
        }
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
