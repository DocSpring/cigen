//! The jobs `ungated.yml` leaves out, and what each was waiting on, for the setup job's message
//! when it continues without a plan (#1120): a commit flag (`run_if_flag`), the pipeline's kind
//! (`triggers:`), a comparison with main (`changed_from_main:`) or the pipeline's contexts (its
//! own, or a job's it needs).

use cigen::plugin::protocol::CigenSchema;
use std::collections::BTreeMap;

/// `deploy (a commit flag), lint and after (the pipeline's contexts)`: each reason once, with
/// its jobs. The names hold only `[A-Za-z0-9_-]`, so the text is safe in a double-quoted `echo`.
pub(crate) fn describe(schema: &CigenSchema) -> String {
    let mut by_reason: BTreeMap<usize, Vec<&str>> = BTreeMap::new();
    let mut seen = std::collections::BTreeSet::new();
    for job in &schema.jobs {
        if !seen.insert(job.id.as_str()) {
            continue;
        }
        let reason = if !job.run_if_flag.is_empty() {
            0
        } else if job.limited {
            1
        } else if job.changed_from_main {
            2
        } else if crate::flag_gates::by_contexts(schema, &job.id) {
            3
        } else {
            continue;
        };
        by_reason.entry(reason).or_default().push(&job.id);
    }
    let reasons = [
        "a commit flag",
        "the pipeline's kind, which their triggers name",
        "a comparison with main, for changed_from_main",
        "the pipeline's contexts",
    ];
    let groups: Vec<String> = by_reason
        .iter()
        .map(|(reason, jobs)| format!("{} ({})", and(jobs), reasons[*reason]))
        .collect();
    groups.join(", ")
}

fn and(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}
