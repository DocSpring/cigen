//! The protocol's cases, ported from `crates/passstore`'s tests to need nothing but HTTP: each
//! makes fresh repositories, and asserts only on statuses, bodies and lookups.

mod baselines;
mod keys;
mod refusals;
mod scopes;
mod tokenless;

use crate::client::{Claims, Repository, Store};
use anyhow::Result;

/// A case: its name and what it runs.
pub type Case = (&'static str, fn(&Store) -> Result<()>);

pub const CASES: &[Case] = &[
    (
        "a pull request writes its own scope, whatever its body says",
        scopes::own_scope,
    ),
    (
        "sha and ref come from the token, never the body",
        scopes::from_the_token,
    ),
    (
        "only events that run their own ref's code may record",
        scopes::recording_events,
    ),
    (
        "only a push to the default branch or a trusted ref is trusted",
        scopes::trusted_refs,
    ),
    ("repositories are kept apart", scopes::apart),
    ("a pass answers only its exact key", keys::exact),
    (
        "a record's body picks no repository or scope",
        keys::body_picks_nothing,
    ),
    (
        "a ref claim that isn't a ref is refused",
        refusals::not_a_ref,
    ),
    ("a bad token is refused", refusals::bad_tokens),
    ("a bad body or key is refused", refusals::bad_bodies),
    (
        "a tokenless lookup reads a public repository's trusted passes only",
        tokenless::public,
    ),
    (
        "a tokenless lookup of a private repository, or none, is refused",
        tokenless::private,
    ),
    (
        "a token's repository wins over the body's",
        tokenless::token_wins,
    ),
    (
        "only a push to the default branch records a baseline",
        baselines::only_the_default_branch,
    ),
    (
        "a baseline is never a pass, and needs a token",
        baselines::never_a_pass,
    ),
];

/// A token for repository `id` from `event` on `git_ref`, for the audience `cigen`.
fn token(store: &Store, id: u64, event: &str, git_ref: &str) -> Result<String> {
    store.token(&Claims {
        repository_id: id,
        owner_id: id,
        git_ref: git_ref.into(),
        event: event.into(),
        sha: crate::client::commit_sha(&format!("{event} {git_ref}")),
        audience: "cigen".into(),
    })
}

/// A new repository whose default branch is `main`.
fn with_main(store: &Store) -> Result<u64> {
    store.repository(&Repository {
        default_branch: Some("main".into()),
        ..Repository::default()
    })
}

/// Fails the case with `message` unless `condition` holds.
macro_rules! check {
    ($condition:expr, $($message:tt)+) => {
        anyhow::ensure!($condition, $($message)+)
    };
}
pub(crate) use check;
