//! A local package reached through a symbolic link git tracks (#445): `link:packages/client-ts`
//! where `packages` or `packages/client-ts` is a tracked link to `../../packages/client-ts`. git
//! tracks the link, not the paths under it, so each link on the way is replaced by where it leads
//! in the repository; the link itself is an input too, so pointing it elsewhere moves the hash.
use super::refs::Refs;
use crate::modules::paths::anchored;
use anyhow::Result;
use std::path::Path;

/// Links followed for one path before cigen gives up (a loop of links).
const MOST_LINKS: usize = 32;

impl Refs<'_, '_> {
    /// `path` with each tracked link on the way replaced by where it leads, each link passed added
    /// to the job's inputs. A link that leads out of the project or by an absolute path is left
    /// as it is, so the path stays one git doesn't track, and the job runs.
    pub(super) fn through_links(&mut self, path: &str) -> Result<String> {
        let mut path = path.to_string();
        for _ in 0..MOST_LINKS {
            let Some((link, resolved)) = first_link(self.state.root, &path)? else {
                return Ok(path);
            };
            self.state.patterns.insert(anchored(".", &link));
            path = resolved;
        }
        Ok(path)
    }
}

/// The first tracked link among `path`'s folders and itself, and `path` with it resolved, when
/// it leads to a relative path inside the project.
fn first_link(root: &Path, path: &str) -> Result<Option<(String, String)>> {
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    for end in 1..=parts.len() {
        let link = parts[..end].join("/");
        // tree: whether a path the checkout has is a symbolic link
        let Ok(meta) = std::fs::symlink_metadata(root.join(&link)) else {
            return Ok(None);
        };
        // tree: the metadata just read
        if !meta.file_type().is_symlink() {
            continue;
        }
        if !matches!(
            crate::tree::entry(root, Path::new(&link))?,
            crate::tree::Entry::File { .. }
        ) {
            return Ok(None);
        }
        // tree: where a tracked link leads
        let text = std::fs::read_link(root.join(&link))?;
        let Some(text) = text.to_str().filter(|text| !text.starts_with('/')) else {
            return Ok(None);
        };
        let mut resolved: Vec<&str> = parts[..end - 1].to_vec();
        for part in text.split('/').chain(parts[end..].iter().copied()) {
            match part {
                "" | "." => {}
                ".." => {
                    if resolved.pop().is_none() {
                        return Ok(None);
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
        return Ok(Some((link, resolved)));
    }
    Ok(None)
}
