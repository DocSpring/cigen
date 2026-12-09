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

/// The `github` context's properties that hold the same value in a merge group and in the push
/// of the commit it tested, or differ only from run to run as between any two runs (`run_id`):
/// the commit, the repository, the runner's paths, the run's numbers, the API's addresses, and
/// the names of the workflow, job and step. `workflow_ref`, `workflow_sha`, `ref…`, `event…`,
/// `actor` and the rest name the event, the ref or who triggered it.
pub const SAME_FOR_EVERY_EVENT: &[&str] = &[
    "sha",
    "repository",
    "repository_id",
    "repository_owner",
    "repository_owner_id",
    "workspace",
    "run_id",
    "run_number",
    "run_attempt",
    "server_url",
    "api_url",
    "graphql_url",
    "workflow",
    "job",
    "action",
    "token",
];

/// The `GITHUB_*` variables [`SAME_FOR_EVERY_EVENT`] allows, beside `GITHUB_ACTIONS` and the
/// files a step writes to (`GITHUB_OUTPUT`, `GITHUB_ENV`, `GITHUB_PATH`, `GITHUB_STEP_SUMMARY`,
/// `GITHUB_STATE`).
const SAME_VARIABLES: &[&str] = &["actions", "output", "env", "path", "step_summary", "state"];

/// Whether `text` (a job's config, or its workflow's `env` and `defaults`) reads nothing of the
/// `github` context or the `GITHUB_*` variables but what's the same for every event
/// ([`SAME_FOR_EVERY_EVENT`]). An allow-list, so it fails closed: any other property, the whole
/// context (`github`, `github.*`, `github['…']`, `toJSON(github)`), `actions/github-script` or a
/// mention in a comment or a string all count as reading the event. Case-insensitive, as
mod git;

/// GitHub's names are.
pub fn reads_only_what_every_event_shares(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    // The event payload by its path (`$RUNNER_TEMP/_github_workflow/event.json` on the host,
    // `/github/workflow/event.json` in a container), and the ref through git.
    if text.contains("github-script")
        || text.contains("_github_workflow")
        || text.contains("/github/workflow")
        || git::reads_the_ref_through_git(&text)
    {
        return false;
    }
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let property = |rest: &str| -> String { rest.chars().take_while(|c| word(*c)).collect() };
    text.match_indices("github").all(|(at, _)| {
        let before = text[..at].chars().next_back();
        // Part of a longer name (`mygithub`), a host (`api.github.com`) or a path
        // (`actions/github-…`, `https://github.com`): not the context.
        if before.is_some_and(|c| word(c) || c == '.' || c == '/' || c == '-') {
            return true;
        }
        let rest = &text[at + "github".len()..];
        if let Some(variable) = rest.strip_prefix('_') {
            let name = property(variable);
            return SAME_FOR_EVERY_EVENT.contains(&name.as_str())
                || SAME_VARIABLES.contains(&name.as_str());
        }
        if rest.starts_with(|c: char| word(c) || c == '-') {
            // `githubusercontent`, `github-pages`: another name.
            return true;
        }
        let rest = rest.trim_start();
        match rest.strip_prefix('.') {
            // `github.com` is the host, never a property; `github.*` (no name) is every one.
            Some(after) => {
                let name = property(after.trim_start());
                name == "com" || SAME_FOR_EVERY_EVENT.contains(&name.as_str())
            }
            None => false,
        }
    })
}

/// `text` without its tests of the branch and the event (`github.ref == 'refs/heads/<branch>'`,
/// `github.event_name == '<event>'`), as cigen's modules write them in the condition that decides
/// whether a dependency cache is saved, which never changes a job's result. Only for those
/// conditions of the steps a module added: a user's read of the event or the ref still counts.
pub fn without_cache_save_tests(text: &str) -> String {
    // The default branch's ref, as a module writes it when its `save_branch` is unset.
    let mut text = text.replace(
        "github.ref == format('refs/heads/{0}', github.event.repository.default_branch)",
        "true",
    );
    for start in ["github.ref == 'refs/heads/", "github.event_name == '"] {
        while let Some(at) = text.find(start) {
            let value = at + start.len();
            let Some(end) = text[value..].find('\'') else {
                break;
            };
            text.replace_range(at..value + end + 1, "true");
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::reads_only_what_every_event_shares as shared;
    use super::{recording_event, without_cache_save_tests};

    #[test]
    fn a_cache_saves_branch_and_event_tests_come_out() {
        for gate in [
            format!("github.ref == 'refs/heads/main' && {}", recording_event()),
            "github.ref == 'refs/heads/release/1.x' && github.event_name == 'push'".to_string(),
            "runner.os == 'Linux' && github.ref == 'refs/heads/main' && steps.x.outputs.count != '0'"
                .to_string(),
        ] {
            assert!(shared(&without_cache_save_tests(&gate)), "{gate}");
        }
        // As #504's modules write them (module_kache's golden): the unset default, the remote
        // writer's `save-cache`, and the write environment's name.
        for gate in [
            "${{ (github.event_name == 'schedule' || github.ref == format('refs/heads/{0}', github.event.repository.default_branch)) && (github.event_name == 'push' || github.event_name == 'pull_request' || github.event_name == 'merge_group' || github.event_name == 'workflow_dispatch' || github.event_name == 'schedule') }}",
            "${{ github.ref == format('refs/heads/{0}', github.event.repository.default_branch) && github.event_name == 'push' }}",
            "${{ github.ref == format('refs/heads/{0}', github.event.repository.default_branch) && github.event_name == 'push' && 'kache-write' || '' }}",
        ] {
            assert!(shared(&without_cache_save_tests(gate)), "{gate}");
        }
        // Anything else of the event still counts, inside a module's condition too.
        for other in [
            "github.ref == format('refs/heads/{0}', github.event.repository.name)",
            "github.event.repository.default_branch == 'main'",
            "github.event_name == 'push' && github.event.head_commit.message != ''",
        ] {
            assert!(!shared(&without_cache_save_tests(other)), "{other}");
        }
        // The event file by its path, and the ref through git.
        for other in [
            "cat $RUNNER_TEMP/_github_workflow/event.json",
            "grep ref /github/workflow/event.json",
            "${{ runner.temp }}/_github_workflow/event.json",
            "git branch --show-current",
        ] {
            assert!(!shared(other), "{other}");
        }
        // Anything else of the context still counts.
        let other = "github.ref == 'refs/heads/main' && github.actor == 'me'";
        assert!(!shared(&without_cache_save_tests(other)));
        assert!(!shared(&without_cache_save_tests(
            "github.ref_name == 'main'"
        )));
    }

    #[test]
    fn what_every_event_shares_is_allowed() {
        for text in [
            "cargo test --workspace",
            "${{ github.sha }} ${{ github.token }} ${{ github.workspace }} ${{ github.run_id }}",
            "${{ github.repository }}/${{ github.repository_owner }} ${{ GitHub.Run_Attempt }}",
            "${{ github.server_url }}/${{ github.repository }}/actions/runs/${{ github.run_id }}",
            "echo x >> \"$GITHUB_OUTPUT\" \"$GITHUB_ENV\" $GITHUB_PATH $GITHUB_STEP_SUMMARY",
            "cd $GITHUB_WORKSPACE && git rev-parse $GITHUB_SHA ${GITHUB_RUN_NUMBER}",
            "curl https://github.com/owner/repo https://api.github.com raw.githubusercontent.com",
            "uses: actions/checkout@v6",
            "see github.com for more",
        ] {
            assert!(shared(text), "{text}");
        }
    }

    #[test]
    fn anything_else_of_the_context_reads_the_event() {
        for text in [
            "if: github.event_name == 'push'",
            "if: GitHub.Event_Name == 'push'",
            "${{ github .event_name }}",
            "${{ github.event.pull_request.number }}",
            "${{ github.ref_name }}",
            "github.ref == 'refs/heads/main'",
            "${{ github.head_ref }} ${{ github.base_ref }}",
            "${{ github.workflow_ref }}",
            "${{ github.job_workflow_ref }}",
            "${{ github.workflow_sha }}",
            "${{ github.actor }}",
            "${{ github.triggering_actor }}",
            "${{ contains(github.*, 'push') }}",
            "${{ toJSON(github.*) }}",
            "${{ github['event_name'] }}",
            "${{ github[format('{0}', 'ref')] }}",
            "${{ toJSON(github) }}",
            "${{ fromJSON(toJSON(github)).ref }}",
            "[ \"$GITHUB_EVENT_NAME\" = push ]",
            "cat \"$GITHUB_EVENT_PATH\"",
            "echo ${GITHUB_REF} $GITHUB_REF_NAME $GITHUB_HEAD_REF $GITHUB_BASE_REF",
            "echo \"$GITHUB_WORKFLOW_REF\" | grep -q @refs/heads/main",
            "echo $GITHUB_ACTOR",
            "uses: actions/github-script@v8",
            "echo github",
        ] {
            assert!(!shared(text), "{text}");
        }
    }
}
