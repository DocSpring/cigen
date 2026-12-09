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

/// Whether `text` (a job's config: its steps, env, `if:` and the rest) may read the event or the
/// ref it runs under: `github.event…`, `github.ref…`, `github.head_ref`, `github.base_ref`, the
/// `GITHUB_EVENT…`, `GITHUB_REF…`, `GITHUB_HEAD_REF` and `GITHUB_BASE_REF` variables, the whole
/// `github` context (`github['event_name']`, `toJSON(github)`) or `actions/github-script`. Such a
/// job may do something on one event it skipped on another, so a pass on one never stands for
/// another (`main` after the queue). Case-insensitive, as GitHub's property names are; it fails
/// closed, so a mention in a comment or a string counts too.
pub fn reads_event_or_ref(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    const READS: &[&str] = &[
        "github.event",
        "github.ref",
        "github.head_ref",
        "github.base_ref",
        "github_event",
        "github_ref",
        "github_head_ref",
        "github_base_ref",
        "github-script",
    ];
    if READS.iter().any(|read| text.contains(read)) {
        return true;
    }
    // The whole context: `github` not followed by a property (`github.sha`) or more of a name
    // (`github_output`, `github.com`).
    text.match_indices("github").any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + "github".len()..].chars().next();
        !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '/')
            && !after.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
    })
}

#[cfg(test)]
mod tests {
    use super::reads_event_or_ref;

    #[test]
    fn a_read_of_the_event_or_the_ref_in_any_spelling_counts() {
        for text in [
            "if: github.event_name == 'push'",
            "if: GitHub.Event_Name == 'push'",
            "${{ github.event.pull_request.number }}",
            "${{ github.ref_name }}",
            "github.ref == 'refs/heads/main'",
            "${{ github.head_ref }}",
            "${{ github.base_ref }}",
            "[ \"$GITHUB_EVENT_NAME\" = push ]",
            "cat \"$GITHUB_EVENT_PATH\"",
            "echo ${GITHUB_REF}",
            "echo $GITHUB_REF_NAME",
            "echo $GITHUB_HEAD_REF $GITHUB_BASE_REF",
            "${{ github['event_name'] }}",
            "${{ toJSON(github) }}",
            "${{ fromJSON(toJSON(github)).ref }}",
            "uses: actions/github-script@v8",
        ] {
            assert!(reads_event_or_ref(text), "{text}");
        }
    }

    #[test]
    fn other_github_reads_and_names_dont() {
        for text in [
            "${{ github.sha }} ${{ github.token }} ${{ github.workspace }} ${{ github.run_id }}",
            "echo x >> \"$GITHUB_OUTPUT\" \"$GITHUB_ENV\" $GITHUB_SHA $GITHUB_WORKSPACE",
            "curl https://github.com/owner/repo",
            "uses: actions/checkout@v6",
            "cargo test --workspace",
            "refs and events in plain words",
        ] {
            assert!(!reads_event_or_ref(text), "{text}");
        }
    }
}
