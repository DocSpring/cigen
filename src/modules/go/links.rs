//! A folder `go.work` or a `replace` names, reached through a symbolic link git tracks
//! (`replace x => ./lib` where `lib` links to `third_party/lib`). git tracks the link, not the
//! paths under it, so `lib/go.mod` would hash as nothing: each link on the way is replaced by
//! where it leads in the repository, and the link itself is an input too, so pointing it
//! elsewhere moves the hash. A link that leaves the repository, is absolute, is ignored or
//! loops is an error, like a folder outside the repository. The same walk as the `node`
//! module's (#481).
use anyhow::{Result, bail};
use std::path::Path;

/// Links followed for one path before cigen gives up (a loop of links).
const MOST_LINKS: usize = 32;

/// `path` with each tracked link on the way replaced by where it leads, and the links passed.
/// `file` names it, for the error.
pub(super) fn resolve(root: &Path, file: &str, path: &str) -> Result<(String, Vec<String>)> {
    let mut current = path.to_string();
    let mut passed = Vec::new();
    for _ in 0..MOST_LINKS {
        match first_link(root, &current)? {
            Step::Plain => return Ok((current, passed)),
            Step::Link(link, resolved) => {
                passed.push(link);
                current = resolved;
            }
            Step::Out(link) => bail!(
                "`{file}` names the folder `{path}`, reached through the symbolic link `{link}`, which leads outside the repository or is one git ignores, so cigen can't hash it; point the link inside the repository, or name the folder it leads to"
            ),
        }
    }
    bail!(
        "`{file}` names the folder `{path}`, whose symbolic links loop, so cigen can't hash it; name the folder they lead to"
    )
}

/// Refuses a module `path` that is, or is inside, a symbolic link: the go command follows it,
/// but cigen would look for the module's files at the link (`svc/go.mod`), where git has none.
pub(super) fn refuse_in_path(root: &Path, path: &str) -> Result<()> {
    match first_link(root, path)? {
        Step::Plain => Ok(()),
        Step::Link(link, resolved) => bail!(
            "`path: {path}` is reached through the symbolic link `{link}`, which cigen doesn't follow for `path`; set `path: {resolved}`, the folder it leads to"
        ),
        Step::Out(link) => bail!(
            "`path: {path}` is reached through the symbolic link `{link}`, which leads outside the repository or is one git ignores; set `path:` to the module's folder in the repository"
        ),
    }
}

/// What the first link among a path's folders and itself does.
enum Step {
    /// There's no link on the way (or the path isn't there at all).
    Plain,
    /// The link, and the path with it resolved inside the project.
    Link(String, String),
    /// A link that leaves the project, is absolute, or that git ignores.
    Out(String),
}

/// The first link among `path`'s folders and itself, resolved.
fn first_link(root: &Path, path: &str) -> Result<Step> {
    let parts: Vec<&str> = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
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
        // A link not yet committed counts, as any file the disk answers for does (`tree`).
        if !matches!(
            crate::tree::entry(root, Path::new(&link))?,
            crate::tree::Entry::File { .. }
                | crate::tree::Entry::Untracked
                | crate::tree::Entry::Disk
        ) {
            return Ok(Step::Out(link));
        }
        // tree: where a tracked link leads
        let text = std::fs::read_link(root.join(&link))?;
        let Some(text) = text.to_str().filter(|text| !text.starts_with('/')) else {
            return Ok(Step::Out(link));
        };
        let mut resolved: Vec<&str> = parts[..end - 1].to_vec();
        for part in text.split('/').chain(parts[end..].iter().copied()) {
            match part {
                "" | "." => {}
                ".." => {
                    if resolved.pop().is_none() {
                        return Ok(Step::Out(link));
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
