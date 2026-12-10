//! `planner: { gate_name }` (#577): the name a workflow's gate reports its check under, so a
//! project that already requires a check by name can point that rule at the gate. Branch
//! protection and rulesets match a required check by its name alone, across every workflow, so
//! the name must be a fixed text that no other check of the repository can report under: no
//! other gate's, and no job's, in any workflow (`collisions`). A check under that name that isn't
//! the gate could pass the rule in its place.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::CigenConfig;
use std::collections::BTreeMap;

mod collisions;
pub use collisions::collisions;

/// The prefix of every job cigen adds (`cigen_plan`, `cigen_gate_<workflow>`,
/// `cigen_skipped_<job>`), which no gate name may take.
const RESERVED: &str = "cigen_";

/// A name as a required check is matched: trimmed, case ignored.
pub(super) fn folded(name: &str) -> String {
    name.trim().to_lowercase()
}

/// A character a check's name shows as nothing: a control character, or a zero-width or
/// byte-order mark that would make two names that look the same differ.
fn invisible(c: char) -> bool {
    c.is_control() || matches!(c, '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}')
}

/// Each workflow's `gate_name`, with the path it's set at.
fn gate_names(config: &CigenConfig) -> impl Iterator<Item = (&str, &str)> {
    config.workflows.iter().filter_map(|(name, workflow)| {
        let gate_name = workflow.planner.as_ref()?.gate_name.as_deref()?;
        Some((name.as_str(), gate_name))
    })
}

fn error(workflow: &str, message: String, fix: &str) -> ConfigError {
    ConfigError::new(ErrorCode::InvalidGateName, message)
        .at(&["workflows", workflow, "planner", "gate_name"])
        .suggest(fix.to_string())
}

/// What the config alone can refuse: an empty name, one with spaces at either end or a control
/// character, an expression, one in cigen's reserved prefix, and one two workflows share.
pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    let mut taken: BTreeMap<String, &str> = BTreeMap::new();
    for (name, gate_name) in gate_names(config) {
        let refusal = if gate_name.trim().is_empty() {
            Some((
                format!("workflow `{name}`'s `gate_name` is empty"),
                "Name the check the gate reports under, such as the required check it replaces, or remove `gate_name`.",
            ))
        } else if gate_name.trim() != gate_name || gate_name.chars().any(invisible) {
            Some((
                format!(
                    "workflow `{name}`'s `gate_name` {gate_name:?} has spaces at an end, a control character or an invisible one, which GitHub doesn't show in a check's name"
                ),
                "Write the name as it appears in the required checks, without spaces at either end or line breaks.",
            ))
        } else if gate_name.contains("${{") {
            Some((
                format!(
                    "workflow `{name}`'s `gate_name` `{gate_name}` is an expression, but a required check is matched by a fixed name"
                ),
                "Write the check's name as plain text.",
            ))
        } else if folded(gate_name).starts_with(RESERVED) {
            Some((
                format!(
                    "workflow `{name}`'s `gate_name` `{gate_name}` starts with `{RESERVED}`, which names the jobs cigen adds (another workflow's gate, the planner, a stand-in)"
                ),
                "Use a name that doesn't start with `cigen_`, or leave `gate_name` out for the gate's own id.",
            ))
        } else {
            None
        };
        if let Some((message, fix)) = refusal {
            errors.push(error(name, message, fix));
            continue;
        }
        if let Some(other) = taken.insert(folded(gate_name), name) {
            errors.push(error(
                name,
                format!("workflows `{other}` and `{name}` both name their gate `{gate_name}` (case and spaces at the ends don't count): a required check of that name would pass when either gate did"),
                "Give each workflow's gate a name of its own.",
            ));
        }
    }
    errors
}
