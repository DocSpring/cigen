//! The notes a replay report gives: what its model assumes, and what it found it couldn't model.

use super::commit::State;
use super::runs;

/// What every replay assumes, and which way each assumption moves the estimate.
const NOTES: &[&str] = &[
    "every commit counts as a push of its own; CI runs only on the last commit of each push, so \
     a branch pushed several commits at a time skips less than this says.",
    "every run is assumed to pass; a failed run records no pass, so real CI skips less.",
    "GitHub's cache has a size limit per repository (10 GB by default) and evicts the oldest \
     entries past it, so pass markers can go before 7 days and real CI skips less.",
    "pull requests aren't modelled; in CI they can also reuse the branch's passes, so real CI \
     skips more there.",
    "a GitHub `strategy.matrix` job counts one run per entry. In CI each entry has its own hash \
     and skips on its own, but every entry hashes the same inputs, so with every run passing they \
     skip or run together.",
];

pub(super) fn notes(
    state: &State,
    floating: Option<String>,
    images: Option<String>,
) -> Vec<String> {
    let mut notes: Vec<String> = NOTES.iter().map(|note| note.to_string()).collect();
    notes.extend(floating);
    notes.extend(images);
    if state.other_providers {
        notes.push(
            "only the GitHub workflows are modelled: CircleCI skips in a setup workflow replay \
             doesn't model yet."
                .to_string(),
        );
    }
    if !state.unlisted_matrix.is_empty() {
        let jobs: Vec<&str> = state.unlisted_matrix.iter().map(String::as_str).collect();
        notes.push(format!(
            "the `strategy.matrix` of {} comes from an expression, so each counts as one run per \
             commit however many entries it has.",
            jobs.join(", ")
        ));
    }
    if state.no_cigen {
        notes.push(
            "jobs and matrix entries on another OS or architecture than the `cigen_install` job \
             always run: they can't run the cigen the `cigen_install` job builds, and `cigen \
             generate` refuses their `inputs`."
                .to_string(),
        );
    }
    if let Some(error) = &state.planner_unread {
        notes.push(format!(
            "replay couldn't read a `skip: planner` workflow as the planner would ({error}), so \
             every run at those commits counts as ran."
        ));
    }
    if let Some(version) = &state.no_windows_release {
        notes.push(format!(
            "Windows jobs and matrix entries always run: the release install step installs the \
             cigen that generated the workflow, and cigen {version} has no Windows release (the \
             first is {}). Set CIGEN_REPLAY_VERSION to model another release.",
            runs::FIRST_WINDOWS_RELEASE
        ));
    }
    notes
}

/// What a CircleCI replay assumes, and what it found it couldn't model.
pub(super) fn circleci(
    branch: &str,
    expiry_days: Option<u64>,
    found: &super::circleci::Found,
) -> Vec<String> {
    let mut notes = vec![
        format!(
            "each commit is a push of its own to `{branch}`, with every pipeline parameter at its \
             default. Schedules, API triggers and parameters set by hand aren't replayed, and \
             CircleCI runs only the last commit of each push, so a branch pushed several commits \
             at a time skips less than this says."
        ),
        "every run is assumed to pass; a failed run records no pass, so real CI skips less."
            .to_string(),
        match expiry_days {
            Some(days) => format!(
                "a pass lasts {days} days from when it's saved, as CircleCI's cache keeps an \
                 entry (15 days unless the organization's usage controls change it; \
                 `--expiry-days`). A hit doesn't renew it."
            ),
            None => "passes never expire (`--no-expiry`); CircleCI's cache drops an entry 15 \
                     days after it's saved unless the organization changes that, so real CI \
                     skips less."
                .to_string(),
        },
        "placements aren't replayed: every job runs in its default form, as with the \
         placements' `force_default` set, and `when_placed` jobs don't run."
            .to_string(),
        "approvals count as approved: the jobs after one count as runs.".to_string(),
    ];
    if found.failed > 0 {
        notes.push(format!(
            "at {} commits a setup step failed or replay couldn't read it, so every job there \
             counts as ran (first: {}).",
            found.failed,
            found.first_failure.as_deref().unwrap_or("unknown")
        ));
    }
    notes
}
