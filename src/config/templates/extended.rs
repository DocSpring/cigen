//! A job's `extends`: the templates it names, each defined and named once.

use super::{Templates, error};
use crate::config::error::ConfigError;
use crate::config::layout::Document;
use serde_yaml::Value;
use std::collections::BTreeSet;

impl Templates {
    /// The template names `extends` lists, each defined and listed once.
    pub(super) fn extended(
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
                errors.push(self.undefined(name, document, at));
            }
        }
        if errors.is_empty() {
            Ok(names)
        } else {
            Err(errors)
        }
    }

    /// The error for `extends` naming `name`, which isn't a template: one with errors (reported
    /// where it's defined), or one that isn't defined, with where to define it in this layout.
    fn undefined(&self, name: &str, document: &Document, at: &[&str]) -> ConfigError {
        if self.refused.contains(name) {
            return error(
                document,
                at,
                format!(
                    "`extends` names template `{name}`, which has errors (reported where it's defined)"
                ),
            );
        }
        let error = error(
            document,
            at,
            format!("`extends` names template `{name}`, which isn't defined"),
        );
        let known: Vec<&str> = self.by_name.keys().map(String::as_str).collect();
        if !known.is_empty() {
            return error.suggest(format!("Templates: {}.", known.join(", ")));
        }
        // Named after the directory the config was read from, which needn't be `.cigen`.
        error.suggest(match &document.directory {
            None => "Define it under the top-level `templates:`.".to_string(),
            Some(dir) => {
                let dir = dir.file_name().map_or_else(
                    || dir.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                );
                format!("Define it in `{dir}/templates/{name}.yml`.")
            }
        })
    }
}
