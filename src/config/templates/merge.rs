//! Merging a job's templates, in order, and then the job's own settings (see the parent module
//! for the rules), recording where each setting a template touched came from.

use super::{JOINED_KEYS, MAP_KEYS, ONE_PLACE_KEYS, SCALAR_KEYS, error, origin, show};
use crate::config::error::ConfigError;
use crate::config::layout::Document;
use crate::schema::TemplateOrigin;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

const THE_JOB: &str = "the job";

#[derive(Default)]
struct Merged {
    job: Mapping,
    /// Where each map entry and plain value came from, by key (`env.A`, `image`).
    sources: BTreeMap<String, String>,
    origins: Vec<TemplateOrigin>,
}

impl Merged {
    /// Sets `key` (shown as `shown`) in `target` to `value` from `source`, recording it when a
    /// template set it or the job replaced a template's value.
    fn set(&mut self, shown: String, value: &Value, source: &str, previous: Option<Value>) {
        let replaced = previous.filter(|old| old != value);
        if replaced.is_none() && source == THE_JOB {
            return;
        }
        if replaced.is_none() && self.sources.contains_key(&shown) {
            return; // the same value again: it keeps its first source
        }
        let before = self.sources.get(&shown).cloned();
        self.origins.retain(|record| record.key != shown);
        let replaced = replaced.as_ref().zip(before.as_deref());
        self.origins
            .push(origin(shown.clone(), value, source, replaced));
        self.sources.insert(shown, source.to_string());
    }
}

/// `own` with `layers` (each `(source, template)`) merged under it.
pub(super) fn merge(
    layers: &[(String, &Mapping)],
    own: Mapping,
    document: &Document,
    at: &[&str],
) -> Result<(Value, Vec<TemplateOrigin>), Vec<ConfigError>> {
    let mut merged = Merged::default();
    let mut errors = Vec::new();
    let all = layers
        .iter()
        .map(|(source, layer)| (source.as_str(), *layer))
        .chain(std::iter::once((THE_JOB, &own)));
    for (source, layer) in all {
        for (key, value) in layer {
            let name = key.as_str().unwrap_or_default();
            if MAP_KEYS.contains(&name) {
                merge_map(&mut merged, key, name, value, source);
            } else if SCALAR_KEYS.contains(&name) {
                let previous = merged.job.insert(key.clone(), value.clone());
                merged.set(name.to_string(), value, source, previous);
            } else if name == "inputs" && join_inputs(&mut merged, key, value, source) {
                // One side was `{ include, exclude }`: joined as that form.
            } else if JOINED_KEYS.contains(&name) {
                join(&mut merged, key, name, value, source);
            } else if ONE_PLACE_KEYS.contains(&name) {
                if let Some(first) = merged.sources.get(name) {
                    errors.push(
                        error(
                            document,
                            at,
                            format!(
                                "`{name}` is set by {first} and by {source}: cigen can't merge it, since its order and entries both matter"
                            ),
                        )
                        .suggest(format!("Set `{name}` in one place: the job or one of its templates.")),
                    );
                    continue;
                }
                merged.job.insert(key.clone(), value.clone());
                merged.set(name.to_string(), value, source, None);
            } else {
                // The job's own keys templates can't hold (`needs`, `steps`, `extends`), and
                // anything unknown, which reading the job reports.
                merged.job.insert(key.clone(), value.clone());
            }
        }
    }
    if errors.is_empty() {
        Ok((Value::Mapping(merged.job), merged.origins))
    } else {
        Err(errors)
    }
}

/// Merges map `value` into the job's `key` by entry. A null (`env:` left empty) has no entries,
/// so it keeps what earlier layers set; anything else but a mapping replaces it, so reading the
/// job reports the type.
fn merge_map(merged: &mut Merged, key: &Value, name: &str, value: &Value, source: &str) {
    if value.is_null() {
        if !merged.job.contains_key(key) {
            merged.job.insert(key.clone(), Value::Null);
        }
        return;
    }
    let Value::Mapping(entries) = value else {
        merged.job.insert(key.clone(), value.clone());
        return;
    };
    for (entry, entry_value) in entries {
        let target = merged
            .job
            .entry(key.clone())
            .or_insert_with(|| Value::Mapping(Mapping::new()));
        if !target.is_mapping() {
            *target = Value::Mapping(Mapping::new());
        }
        let Value::Mapping(target) = target else {
            unreachable!("just made a mapping");
        };
        let previous = target.insert(entry.clone(), entry_value.clone());
        let shown = match entry.as_str() {
            Some(entry) => format!("{name}.{entry}"),
            None => format!("{name}.{}", show(entry)),
        };
        merged.set(shown, entry_value, source, previous);
    }
}

/// Adds list `value` (or a single item) to the job's `key`, skipping items it has. A null has no
/// items.
fn join(merged: &mut Merged, key: &Value, name: &str, value: &Value, source: &str) {
    if value.is_null() {
        if !merged.job.contains_key(key) {
            merged.job.insert(key.clone(), Value::Null);
        }
        return;
    }
    let items = match value {
        Value::Sequence(items) => items.clone(),
        other => vec![other.clone()],
    };
    let target = merged
        .job
        .entry(key.clone())
        .or_insert_with(|| Value::Sequence(Vec::new()));
    match target {
        Value::Null => *target = Value::Sequence(Vec::new()),
        Value::String(_) => *target = Value::Sequence(vec![target.clone()]),
        _ => {}
    }
    let Value::Sequence(target) = target else {
        merged.job.insert(key.clone(), value.clone());
        return;
    };
    for item in items {
        if target.contains(&item) {
            continue;
        }
        target.push(item.clone());
        if source != THE_JOB {
            merged
                .origins
                .push(origin(name.to_string(), &item, source, None));
        }
    }
}

/// Joins `inputs` when the job's so far or `value` is `{ include, exclude }` (#436): the includes
/// join in order, then the excludes, so a template's excludes apply to the job's list and a
/// job's to the template's. False when neither is that form, or one isn't a form cigen reads
/// (reading the job then reports it).
fn join_inputs(merged: &mut Merged, key: &Value, value: &Value, source: &str) -> bool {
    let target = merged.job.get(key);
    if !value.is_mapping() && !target.is_some_and(Value::is_mapping) {
        return false;
    }
    let (Some((mut include, mut exclude)), Some((more_include, more_exclude))) = (
        target.map_or(Some((Vec::new(), Vec::new())), input_parts),
        input_parts(value),
    ) else {
        return false;
    };
    for item in more_include {
        if include.contains(&item) {
            continue;
        }
        if source != THE_JOB {
            merged
                .origins
                .push(origin("inputs".to_string(), &item, source, None));
        }
        include.push(item);
    }
    for item in more_exclude {
        if exclude.contains(&item) {
            continue;
        }
        // Recorded so validate can warn when it removes a file the job's own include names.
        if source != THE_JOB {
            merged
                .origins
                .push(origin("inputs.exclude".to_string(), &item, source, None));
        }
        exclude.push(item);
    }
    let mut joined = Mapping::new();
    joined.insert("include".into(), Value::Sequence(include));
    // An empty `exclude` is refused when written, so it's left out.
    if !exclude.is_empty() {
        joined.insert("exclude".into(), Value::Sequence(exclude));
    }
    merged.job.insert(key.clone(), Value::Mapping(joined));
    true
}

/// `inputs` as its includes and excludes: one glob, a list, or `{ include, exclude }` with only
/// lists. `None` for anything else.
fn input_parts(value: &Value) -> Option<(Vec<Value>, Vec<Value>)> {
    match value {
        Value::Null => Some((Vec::new(), Vec::new())),
        Value::String(_) => Some((vec![value.clone()], Vec::new())),
        Value::Sequence(items) => Some((items.clone(), Vec::new())),
        Value::Mapping(mapping) => {
            if mapping
                .keys()
                .any(|key| !matches!(key.as_str(), Some("include" | "exclude")))
            {
                return None;
            }
            let list = |name: &str| match mapping.get(name) {
                None | Some(Value::Null) => Some(Vec::new()),
                Some(Value::Sequence(items)) => Some(items.clone()),
                Some(_) => None,
            };
            Some((list("include")?, list("exclude")?))
        }
        _ => None,
    }
}
