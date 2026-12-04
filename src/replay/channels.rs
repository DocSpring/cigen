//! Floating toolchains in a replay. CI resolves Rust's `stable`, `nightly` or `1.80`, and Node's
//! `22` or `lts/*`, when it hashes (`crate::hashing::floating`), so a job using one reruns after
//! each release. Replay resolves each as of the commit's date (UTC), from Rust's list of every
//! dated manifest and Node's release index, or, with `--no-resolve`, treats it as never
//! changing.

use crate::hashing::floating::{ReplayChannels, Source, utc_date};
use anyhow::{Result, bail};
use std::rc::Rc;

/// How to resolve floating channels at a commit made at `time` (Unix seconds).
pub(super) fn source(resolve: bool, channels: &Rc<ReplayChannels>, time: i64) -> Source {
    if resolve {
        Source::AsOf {
            date: utc_date(time),
            channels: Rc::clone(channels),
        }
    } else {
        Source::Fixed {
            channels: Rc::clone(channels),
        }
    }
}

/// Fails, with the fix, if a commit needed the release list and it couldn't be fetched: the
/// estimate would otherwise count those jobs as running on every commit.
pub(super) fn check(channels: &ReplayChannels) -> Result<()> {
    if let Some(error) = channels.error() {
        bail!(
            "couldn't fetch {error}, which replay needs to resolve floating toolchains ({}) as of \
             each commit. Rerun with network access, or pass `--no-resolve` to treat them as never \
             changing (that overstates skips).",
            channels.seen().join(", ")
        );
    }
    Ok(())
}

/// The note for the channels the replay met, if any.
pub(super) fn note(resolve: bool, channels: &ReplayChannels) -> Option<String> {
    let seen = channels.seen();
    if seen.is_empty() {
        return None;
    }
    let names = seen.join(", ");
    Some(if resolve {
        format!(
            "floating toolchains ({names}) resolve as of each commit's date (UTC) from \
             static.rust-lang.org/manifests.txt and nodejs.org/dist/index.json, so a job using one \
             reruns after each release, as in CI."
        )
    } else {
        format!(
            "floating toolchains ({names}) are treated as never changing (`--no-resolve`); in CI \
             each release reruns the jobs that use them, so real CI skips less than this says."
        )
    })
}
