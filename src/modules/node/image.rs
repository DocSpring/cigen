//! On CircleCI, Node comes from the job's image: a `node` or `cimg/node` image whose tag is an
//! exact Node version (`22.11.0`, `22.11.0-browsers`) that the pin takes in, or any image with
//! `version: preinstalled`. A tag like `22` moves to each new release under the same text, and
//! only the text is hashed, so it would skip a job on a Node it never ran on. An image pinned
//! by digest can't move, so its tag needs only to be within the pin.
use super::Version;
use crate::hashing::floating::{NodeSpec, node_spec};
use crate::modules::versions::is_exact;
use nodejs_semver::Range;

/// Why the job's `image` can't run the pinned Node on CircleCI, if it can't.
pub fn circleci_image_error(image: &str, version: &Version) -> Option<String> {
    let pinned = version.spec()?.trim().to_string();
    let (image, digest) = match image.split_once('@') {
        Some((image, _)) => (image, true),
        None => (image, false),
    };
    let (name, tag) = match image.rsplit_once(':') {
        Some((name, tag)) if !tag.contains('/') => (name, tag),
        _ => (image, "latest"),
    };
    let bare = pinned.trim_start_matches('v');
    // `22.11.0-alpine`: the version, and the variant a suggestion keeps. An exact prerelease pin
    // (`25.0.0-rc.1`) has a `-` of its own, so a tag that starts with it is that version.
    let prerelease = bare
        .split_once('-')
        .is_some_and(|(version, _)| is_exact(version))
        .then(|| tag.strip_prefix(bare))
        .flatten()
        .filter(|rest| rest.is_empty() || rest.starts_with('-'));
    let (tag_version, variant) = match (prerelease, tag.split_once('-')) {
        (Some(rest), _) => (bare, rest.to_string()),
        (None, Some((version, variant))) => (version, format!("-{variant}")),
        (None, None) => (tag, String::new()),
    };
    let suggest = |name: &str| {
        if is_exact(bare) {
            format!("`{name}:{bare}{variant}`")
        } else if bare.chars().all(|c| c.is_ascii_digit() || c == '.') {
            format!(
                "`{name}:{}{variant}`, with the newest `{bare}` release",
                placeholder(bare)
            )
        } else {
            format!("`{name}:<version>{variant}`, with an exact version that `{pinned}` takes in")
        }
    };
    let node_image = matches!(
        name.trim_start_matches("docker.io/"),
        "node" | "library/node" | "cimg/node" | "circleci/node"
    );
    if !node_image {
        return Some(format!(
            "on CircleCI, Node comes from the job's image, and `{image}` isn't a `node` or `cimg/node` image; use one, such as {}, or set `version: preinstalled` to use the Node it has",
            suggest("cimg/node")
        ));
    }
    let range = match node_spec(&pinned) {
        Ok(Some(NodeSpec::Range(range))) => Some(range),
        Ok(None) => None,
        _ => {
            return Some(format!(
                "on CircleCI, Node comes from the job's image, and cigen can't check `{image}` against Node `{pinned}`; pin a version number or range, or set `version: preinstalled`"
            ));
        }
    };
    // What the tag names: one release (`22.11.0`) or a line (`22`, `22.11`) it moves along.
    let tag_range = (!tag_version.is_empty()
        && tag_version.chars().all(|c| c.is_ascii_digit() || c == '.'))
    .then(|| Range::parse(tag_version).ok())
    .flatten();
    let doesnt_have = || {
        Some(format!(
            "the job's image `{image}` doesn't have Node `{pinned}`; use {}, or pin the image's version",
            suggest(name)
        ))
    };
    let moves = || {
        Some(format!(
            "the job's image `{image}` names Node `{tag_version}`, a tag that moves to each new release while the job's hash stays the same, so cigen would skip the job on a Node it never ran on; use an exact version, such as {}",
            suggest(name)
        ))
    };
    match (&range, &tag_range) {
        // An exact pin: the tag must be that release.
        (None, _) if tag_version == bare => None,
        (None, Some(line)) if !is_exact(tag_version) && !digest => {
            match nodejs_semver::Version::parse(bare) {
                Ok(version) if line.satisfies(&version) => moves(),
                _ => doesnt_have(),
            }
        }
        (None, _) => doesnt_have(),
        (Some(_), None) => doesnt_have(),
        (Some(pin), Some(line)) => {
            if pin.allows_all(line) {
                // Every release the tag can name is within the pin.
                if is_exact(tag_version) || digest {
                    None
                } else {
                    moves()
                }
            } else if !digest && !is_exact(tag_version) && pin.allows_any(line) {
                // A line that strays outside the pin, and moves either way.
                moves()
            } else {
                doesnt_have()
            }
        }
    }
}

/// `22` → `22.<minor>.<patch>`, `22.11` → `22.11.<patch>`: the parts an exact tag adds.
fn placeholder(version: &str) -> String {
    match version.split('.').count() {
        1 => format!("{version}.<minor>.<patch>"),
        2 => format!("{version}.<patch>"),
        _ => version.to_string(),
    }
}
