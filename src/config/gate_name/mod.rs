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

/// A name as a required check is matched: trimmed, case ignored, a no-break space read as a space.
pub(super) fn folded(name: &str) -> String {
    name.trim()
        .chars()
        .map(|c| if no_break_space(c) { ' ' } else { c })
        .collect::<String>()
        .to_lowercase()
}

/// A space that looks like any other but compares differently.
fn no_break_space(c: char) -> bool {
    matches!(c, '\u{00A0}' | '\u{2007}' | '\u{202F}')
}

/// A character a check's name doesn't show as itself, so two names that look the same could
/// differ, or one could look like another: a control character, a no-break space, Unicode's
/// default-ignorable code points (zero-width characters, joiners, the bidirectional controls a
/// name can be spoofed with, variation selectors, tags), the line and paragraph separators, and
/// the interlinear annotation marks.
fn invisible(c: char) -> bool {
    c.is_control()
        || no_break_space(c)
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{061C}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180B}'..='\u{180F}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF0}'..='\u{FFFB}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0000}'..='\u{E0FFF}'
        )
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
                    "workflow `{name}`'s `gate_name` {gate_name:?} has spaces at an end or invisible characters (control characters, zero-width and bidirectional ones, no-break spaces), which a check's name doesn't show as themselves"
                ),
                "Write the name as it appears in the required checks, in plain characters, without spaces at either end.",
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
