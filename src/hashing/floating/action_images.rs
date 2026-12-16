//! The images a Docker action from another repository runs (#851): `uses: owner/x@v1` is
//! hashed by the commit its ref points to, but its `action.yml` may name
//! `image: docker://x:tag`, or a Dockerfile that builds `FROM x:latest`, and the tag can move
//! to a new image while the commit stays. So cigen reads the action's files at that commit and
//! looks up each image's tag by digest, as a local Docker action's are (STATUS known problem 44).
//!
//! - An action that isn't a Docker action, or a digest-pinned image, needs no lookup.
//! - A file that can't be fetched or read, or an image that can't be looked up, makes the job
//!   run every time.
//! - When the ref itself can't be resolved, the action's own pin already makes the job run.

use super::action::{commit_of, files, in_parallel};
use super::{Resolution, Source, fixed, image, unresolved};

/// The `toolchain` of the pin for a remote action's images.
pub const ACTION_IMAGES: &str = "action-images";

/// What the images of the action `uses` (`owner/repo[/path]@ref`) resolve to, from `source`.
pub(super) fn resolve(uses: &str, source: &Source) -> Resolution {
    let name = format!("the image of action `{uses}`");
    let Some((path, reference)) = uses.split_once('@') else {
        return unresolved(&name, "it isn't `owner/repo@ref`");
    };
    let mut parts = path.splitn(3, '/');
    let (Some(owner), Some(repo)) = (parts.next(), parts.next()) else {
        return unresolved(&name, "it isn't `owner/repo@ref`");
    };
    let repository = format!("{owner}/{repo}");
    let directory = parts.next().unwrap_or("").trim_end_matches('/').to_string();
    let key = format!("{repository}@{reference}");
    // A tag or branch's commit is known only now; replay can't know it at a past commit, and
    // the action's own pin already counts that.
    let commit = match (source, super::action::is_commit(reference)) {
        (_, true) => reference.to_string(),
        (Source::Live, false) => match commit_of(&key) {
            Some(commit) => commit,
            None => return fixed(&name),
        },
        (_, false) => return fixed(&name),
    };
    match images(&repository, &commit, &directory) {
        Ok(images) if images.is_empty() => Resolution {
            value: "no image to look up".to_string(),
            described: format!("{name} at {commit}: not a Docker action, or pinned by digest"),
            release: None,
        },
        Ok(images) => {
            let resolved: Vec<Resolution> = (images.iter())
                .map(|reference| image::resolve(reference, source))
                .collect();
            Resolution {
                value: (resolved.iter().map(|one| one.value.as_str()))
                    .collect::<Vec<_>>()
                    .join("\n"),
                described: format!(
                    "{name} at {commit}: {}",
                    (resolved.iter().map(|one| one.described.as_str()))
                        .collect::<Vec<_>>()
                        .join("; ")
                ),
                release: None,
            }
        }
        Err(why) => {
            let resolution = unresolved(&name, &why);
            if matches!(source, Source::Live) {
                crate::report::warn(
                    "unresolved_action_image",
                    resolution.described.clone(),
                    format!("warning: {}", resolution.described),
                );
            }
            resolution
        }
    }
}

/// Reads the files of every action in `uses` (`owner/repo[/path]@ref`) at its commit, in
/// parallel (#853), so resolving their pins afterwards sends no request. Run after the refs are
/// looked up: a ref that can't be resolved is left to its pin.
pub(super) fn prefetch(uses: &[&str]) {
    let mut targets = std::collections::BTreeSet::new();
    for uses in uses {
        let Some((path, reference)) = uses.split_once('@') else {
            continue;
        };
        let mut parts = path.splitn(3, '/');
        let (Some(owner), Some(repo)) = (parts.next(), parts.next()) else {
            continue;
        };
        let repository = format!("{owner}/{repo}");
        let directory = parts.next().unwrap_or("").trim_end_matches('/').to_string();
        if let Some(commit) = commit_of(&format!("{repository}@{reference}")) {
            targets.insert((repository, commit, directory));
        }
    }
    let targets: Vec<_> = targets.into_iter().collect();
    in_parallel(&targets, |(repository, commit, directory)| {
        let _ = images(repository, commit, directory);
    });
}

/// The image references a tag lookup applies to (digest-pinned ones left out) that the action
/// in `directory` of `repository` runs at `commit`: none for an action that isn't a Docker
/// action.
fn images(repository: &str, commit: &str, directory: &str) -> Result<Vec<String>, String> {
    let at = |file: &str| -> String {
        if directory.is_empty() {
            file.to_string()
        } else {
            format!("{directory}/{file}")
        }
    };
    let fetch = |file: &str| files::at_commit(repository, commit, file);
    let mut metadata = None;
    for file in ["action.yml", "action.yaml"] {
        if let Some(text) = fetch(&at(file))? {
            metadata = Some((at(file), text));
            break;
        }
    }
    let dockerfile = match metadata {
        // A directory with a Dockerfile and no metadata builds it.
        None => at("Dockerfile"),
        Some((file, text)) => {
            let metadata: serde_yaml::Value = serde_yaml::from_str(&text)
                .map_err(|error| format!("`{file}` isn't valid YAML: {error}"))?;
            let runs = &metadata["runs"];
            if runs["using"].as_str() != Some("docker") {
                return Ok(Vec::new());
            }
            let Some(image) = runs["image"].as_str() else {
                return Err(format!("`{file}` names a Docker action with no image"));
            };
            if let Some(reference) = image.strip_prefix("docker://") {
                return Ok(looked_up(vec![reference.to_string()]));
            }
            inside(directory, image)
                .ok_or_else(|| format!("`{file}` names `{image}`, outside the action"))?
        }
    };
    let Some(text) = fetch(&dockerfile)? else {
        return Err(format!("`{repository}` has no `{dockerfile}` at {commit}"));
    };
    let shown = format!("{repository}/{dockerfile}");
    let references = crate::inputs::dockerfile_references(&text, &shown)
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    Ok(looked_up(references))
}

/// `references` but for those pinned by digest, which are exact.
fn looked_up(references: Vec<String>) -> Vec<String> {
    (references.into_iter())
        .filter(|reference| !matches!(image::ImageRef::parse(reference), Ok(None)))
        .collect()
}

/// `path` (`./Dockerfile`, `docker/Dockerfile`) in the action's `directory`, or `None` when it
/// leaves the repository.
fn inside(directory: &str, path: &str) -> Option<String> {
    let mut parts: Vec<&str> = directory
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    if path.starts_with('/') {
        return None;
    }
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::inside;

    #[test]
    fn a_dockerfile_path_stays_in_the_repository() {
        assert_eq!(inside("", "Dockerfile").as_deref(), Some("Dockerfile"));
        assert_eq!(inside("", "./Dockerfile").as_deref(), Some("Dockerfile"));
        assert_eq!(
            inside("a/b", "../Dockerfile").as_deref(),
            Some("a/Dockerfile")
        );
        assert_eq!(inside("a", "../../Dockerfile"), None);
        assert_eq!(inside("", "../Dockerfile"), None);
        assert_eq!(inside("a", "/etc/Dockerfile"), None);
    }
}
