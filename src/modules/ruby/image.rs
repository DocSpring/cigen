//! The CircleCI image the ruby module checks against the version it pins.
use super::Version;
use crate::modules::versions::is_exact;

/// On CircleCI, Ruby comes from the job's image: a `ruby` or `cimg/ruby` image whose tag is an
/// exact Ruby version (`3.4.1`, `3.4.1-browsers`) within the pin, or any image with
/// `version: preinstalled`. A tag like `3.4` moves to each new patch release under the same
/// text, and only the text is hashed, so it would skip a job on a Ruby it never ran on. An image
/// pinned by digest can't move, so its tag needs only to match the pin.
pub fn circleci_image_error(image: &str, version: &Version) -> Option<String> {
    let pinned = version.pinned()?;
    let pinned = pinned.strip_prefix("ruby-").unwrap_or(pinned);
    if image.trim().is_empty() {
        return Some(
            "on CircleCI, Ruby comes from the job's image, and the job has none; set `image:` to a `cimg/ruby` image with an exact version (such as `cimg/ruby:3.4.1`), or to another image with `version: preinstalled`".to_string(),
        );
    }
    let (image, digest) = match image.split_once('@') {
        Some((image, _)) => (image, true),
        None => (image, false),
    };
    let (name, tag) = match image.rsplit_once(':') {
        Some((name, tag)) if !tag.contains('/') => (name, tag),
        _ => (image, "latest"),
    };
    let exact = |name: &str| {
        if is_exact(pinned) {
            format!("`{name}:{pinned}`")
        } else {
            format!("`{name}:{pinned}.<patch>`, with the newest `{pinned}` release")
        }
    };
    let ruby_image = matches!(
        name.trim_start_matches("docker.io/"),
        "ruby" | "library/ruby" | "cimg/ruby" | "circleci/ruby"
    );
    if !ruby_image {
        return Some(format!(
            "on CircleCI, Ruby comes from the job's image, and `{image}` isn't a `ruby` or `cimg/ruby` image; use one, such as {}, or set `version: preinstalled` to use the Ruby it has",
            exact("cimg/ruby")
        ));
    }
    let numeric = !pinned.is_empty() && pinned.chars().all(|c| c.is_ascii_digit() || c == '.');
    if !numeric {
        return Some(format!(
            "on CircleCI, Ruby comes from the job's image, and cigen can't check `{image}` against Ruby `{pinned}`; pin a version number, or set `version: preinstalled`"
        ));
    }
    let tag_version = tag.split('-').next().unwrap_or(tag);
    let within = tag_version == pinned || tag_version.starts_with(&format!("{pinned}."));
    if !within {
        return Some(format!(
            "the job's image `{image}` doesn't have Ruby `{pinned}`; use {}, or pin the image's version",
            exact(name)
        ));
    }
    if !digest && !is_exact(tag_version) {
        return Some(format!(
            "the job's image `{image}` names Ruby `{tag_version}`, a tag that moves to each new patch release while the job's hash stays the same, so cigen would skip the job on a Ruby it never ran on; use an exact version, such as {}",
            exact(name)
        ));
    }
    None
}
