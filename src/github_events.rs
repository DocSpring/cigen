//! The GitHub Actions triggers whose runs may write to a cache that other runs trust (pass
//! markers, a module's build cache): each runs the code of the ref it's on, so what it saves
//! belongs in that ref's cache scope. Every other trigger (`issue_comment`,
//! `pull_request_target`, `workflow_run`, …) runs a trusted branch's workflow on input it doesn't
//! control, and its ref is usually the default branch, whose cache every run reads. Under one of
//! those a job may still read, but never writes.

pub const RECORDING_EVENTS: &[&str] = &[
    "push",
    "pull_request",
    "merge_group",
    "workflow_dispatch",
    "schedule",
];

/// `(github.event_name == 'push' || …)` over [`RECORDING_EVENTS`], for an `if:` or inside
/// `${{ }}`.
pub fn recording_event() -> String {
    let events: Vec<String> = RECORDING_EVENTS
        .iter()
        .map(|event| format!("github.event_name == '{event}'"))
        .collect();
    format!("({})", events.join(" || "))
}
