//! A local package reached through a symbolic link git tracks (#445): `link:packages/client-ts`
//! where `packages` or `packages/client-ts` is a tracked link to `../../packages/client-ts`. git
//! tracks the link, not the paths under it, so each link on the way is replaced by where it leads
//! in the repository; the link itself is an input too, so pointing it elsewhere moves the hash.
//! A link that leaves the project, is absolute, dangles or loops makes the path one cigen can't
//! hash: git lists the link, but a link is hashed by its text and what it reaches in the
//! repository, so the files outside would go unseen.
use super::refs::Refs;
use crate::modules::paths::anchored;
use anyhow::Result;
use std::path::Path;

/// Links followed for one path before cigen gives up (a loop of links).
const MOST_LINKS: usize = 32;

impl Refs<'_, '_> {
    /// `path` with each tracked link on the way replaced by where it leads, each link passed added
    /// to the job's inputs. `None` when a link on the way leads out of the project, by an
    /// absolute path, nowhere, or round in a loop: the caller reports the path as one cigen
    /// can't hash, and the job runs.
    pub(super) fn through_links(&mut self, path: &str) -> Result<Option<String>> {
        let mut path = path.to_string();
        let mut passed = Vec::new();
        for _ in 0..MOST_LINKS {
            match first_link(self.state.root, &path)? {
                Step::Plain => {
                    for link in passed {
                        self.state.patterns.insert(link);
                    }
                    return Ok(Some(path));
                }
                Step::Link(link, resolved) => {
                    passed.push(anchored(".", &link));
                    path = resolved;
                }
                Step::Out => return Ok(None),
            }
        }
        Ok(None)
    }
}

/// What the first link among a path's folders and itself does.
enum Step {
    /// There's no link on the way (or the path isn't there at all).
    Plain,
    /// The link, and the path with it resolved inside the project.
    Link(String, String),
    /// A link that leaves the project, is absolute, or isn't one git tracks.
    Out,
}

/// The first link among `path`'s folders and itself, resolved.
fn first_link(root: &Path, path: &str) -> Result<Step> {
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    for end in 1..=parts.len() {
        let link = parts[..end].join("/");
        // tree: whether a path the checkout has is a symbolic link
        let Ok(meta) = std::fs::symlink_metadata(root.join(&link)) else {
            return Ok(Step::Plain);
        };
        // tree: the metadata just read
        if !meta.file_type().is_symlink() {
            continue;
        }
        if !matches!(
            crate::tree::entry(root, Path::new(&link))?,
            crate::tree::Entry::File { .. }
        ) {
            return Ok(Step::Out);
        }
        // tree: where a tracked link leads
        let text = std::fs::read_link(root.join(&link))?;
        let Some(text) = text.to_str().filter(|text| !text.starts_with('/')) else {
            return Ok(Step::Out);
        };
        let mut resolved: Vec<&str> = parts[..end - 1].to_vec();
        for part in text.split('/').chain(parts[end..].iter().copied()) {
            match part {
                "" | "." => {}
                ".." => {
                    if resolved.pop().is_none() {
                        return Ok(Step::Out);
                    }
                }
                part => resolved.push(part),
            }
        }
        let resolved = if resolved.is_empty() {
            ".".to_string()
        } else {
            resolved.join("/")
        };
        return Ok(Step::Link(link, resolved));
    }
    Ok(Step::Plain)
}
