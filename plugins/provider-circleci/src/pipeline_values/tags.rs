//! The `<< pipeline.… >>` tags in a piece of config (`pipeline_values.rs`).

use serde_yaml::Value;
use std::collections::BTreeSet;

/// Values that differ in every pipeline: a hash holding one never matches.
const PER_PIPELINE: &[&str] = &["pipeline.id", "pipeline.number"];

/// What one piece of config uses.
#[derive(Debug, Default, Clone)]
pub(super) struct Scan {
    pub(super) names: BTreeSet<String>,
    /// Why it can't be planned, if it can't.
    pub(super) opaque: Option<String>,
}

impl Scan {
    pub(super) fn add(&mut self, other: &Scan) {
        self.names.extend(other.names.iter().cloned());
        if self.opaque.is_none() {
            self.opaque.clone_from(&other.opaque);
        }
    }
}

pub(super) fn scan_value(value: &Value) -> Scan {
    let mut scan = Scan::default();
    collect_tags(value, &mut scan);
    scan
}

fn collect_tags(value: &Value, scan: &mut Scan) {
    match value {
        Value::String(text) => scan_text(text, scan),
        Value::Sequence(items) => items.iter().for_each(|item| collect_tags(item, scan)),
        Value::Mapping(map) => map.iter().for_each(|(k, v)| {
            collect_tags(k, scan);
            collect_tags(v, scan);
        }),
        Value::Tagged(tagged) => collect_tags(&tagged.value, scan),
        _ => {}
    }
}

/// Each `<< pipeline.… >>` tag in `text` (spaces after `<<` allowed; `\<<` is a literal `<<`).
fn scan_text(text: &str, scan: &mut Scan) {
    for (at, _) in text.match_indices("<<") {
        if text[..at].ends_with('\\') {
            continue;
        }
        let after = text[at + 2..].trim_start();
        if !after.starts_with("pipeline.") {
            continue;
        }
        let name = after.split(">>").next().unwrap_or_default().trim();
        let plain = after.contains(">>")
            && name
                .strip_prefix("pipeline.")
                .is_some_and(|rest| !rest.is_empty())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
        if !plain {
            scan.opaque
                .get_or_insert_with(|| format!("a pipeline tag cigen can't read (`<< {name}`)"));
        } else if PER_PIPELINE.contains(&name) {
            scan.opaque
                .get_or_insert_with(|| format!("`{name}`, which differs in every pipeline"));
        } else {
            scan.names.insert(name.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Scan, scan_text};

    fn scan(text: &str) -> Scan {
        let mut scan = Scan::default();
        scan_text(text, &mut scan);
        scan
    }

    #[test]
    fn finds_pipeline_tags_and_refuses_what_it_cant_vouch_for() {
        let found = scan("sh run.sh << pipeline.parameters.suite >> <<pipeline.git.branch>>");
        assert_eq!(
            found.names.into_iter().collect::<Vec<_>>(),
            ["pipeline.git.branch", "pipeline.parameters.suite"]
        );
        assert!(found.opaque.is_none());
        assert!(scan("echo << parameters.x >>").names.is_empty());
        assert!(scan("cat \\<<EOF").opaque.is_none());
        assert!(scan("cat \\<< pipeline.git.branch >>").names.is_empty());
        assert!(scan("echo << pipeline.number >>").opaque.is_some());
        assert!(scan("echo << pipeline.id >>").opaque.is_some());
        assert!(
            scan("echo << pipeline.parameters.x | y >>")
                .opaque
                .is_some()
        );
        assert!(scan("echo << pipeline. >>").opaque.is_some());
    }
}
