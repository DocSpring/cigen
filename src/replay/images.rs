//! Image tags in a replay. CI resolves a tag (`rust:latest`) to the digest its registry gives
//! when it hashes, so a job reruns when the tag moves to a new image. No registry keeps a tag's
//! past digests, so replay can't know when one moved: by default a job with one counts as
//! running on every commit (a lower bound), and `--assume-fixed-images` counts the tag as never
//! changing (an upper bound). Docker Hub gives the date a tag was last pushed, which says whether
//! it moved at least once since the first commit replayed. An action by tag or branch
//! (`actions/setup-node@v4`) is counted the same way: no server keeps where a ref pointed.

use super::Options;
use crate::hashing::floating::docker_hub_last_pushed;
use std::collections::{BTreeMap, BTreeSet};

/// The note for the jobs with image tags, if any.
pub(super) fn note(
    options: &Options,
    jobs: &BTreeMap<String, BTreeSet<String>>,
    first_commit: i64,
) -> Option<String> {
    if jobs.is_empty() {
        return None;
    }
    let names: Vec<&str> = jobs.keys().map(String::as_str).collect();
    let tags: BTreeSet<&str> = jobs.values().flatten().map(String::as_str).collect();
    let tags: Vec<&str> = tags.into_iter().collect();
    // An action is `owner/repo@ref`; an image by tag never has an `@`.
    let images: Vec<&str> = tags
        .iter()
        .copied()
        .filter(|tag| !tag.contains('@'))
        .collect();
    let actions = images.len() < tags.len();
    let (names, list) = (names.join(", "), tags.join(", "));
    let (what, kept) = match (images.is_empty(), actions) {
        (_, false) => (
            "run in or beside images by tag",
            "No registry keeps a tag's past digests",
        ),
        (true, true) => (
            "use actions by tag or branch",
            "No server keeps the commits a ref pointed to",
        ),
        (false, true) => (
            "run in or beside images by tag, or use actions by tag or branch,",
            "No registry or server keeps where a tag or branch pointed in the past",
        ),
    };
    if options.resolve_channels && !options.assume_fixed_images {
        return Some(format!(
            "{names} {what} ({list}). {kept}, so replay counts these jobs as running on every \
             commit; in CI they skip until a tag moves, so real CI skips more than this says. \
             `--assume-fixed-images` gives the upper bound."
        ));
    }
    let flag = if options.assume_fixed_images {
        "--assume-fixed-images"
    } else {
        "--no-resolve"
    };
    let mut note = if actions {
        format!(
            "the image tags and action refs of {names} ({list}) are treated as never changing \
             (`{flag}`); in CI a job reruns each time one moves, so real CI skips less than this \
             says."
        )
    } else {
        format!(
            "the image tags of {names} ({list}) are treated as never changing (`{flag}`); in CI a \
             job reruns each time its tag moves to a new image, so real CI skips less than this \
             says."
        )
    };
    note.push_str(&moved(&images, first_commit));
    Some(note)
}

/// What Docker Hub says about each tag's last push since `first_commit` (Unix seconds).
fn moved(tags: &[&str], first_commit: i64) -> String {
    let since = crate::hashing::floating::utc_date(first_commit);
    let mut pushed = Vec::new();
    let mut unknown = Vec::new();
    for tag in tags {
        match docker_hub_last_pushed(tag) {
            Ok(Some(date)) if date.get(..10).is_some_and(|day| day >= since.as_str()) => {
                pushed.push(format!("{tag} on {}", &date[..10]));
            }
            Ok(_) => {}
            Err(_) => unknown.push(*tag),
        }
    }
    let mut text = String::new();
    if !pushed.is_empty() {
        text.push_str(&format!(
            " Docker Hub last pushed {} (UTC), on or after the first commit replayed, so those \
             tags moved during the range or since.",
            pushed.join(", ")
        ));
    }
    if !unknown.is_empty() {
        text.push_str(&format!(
            " Docker Hub couldn't say when {} was last pushed.",
            unknown.join(", ")
        ));
    }
    text
}
