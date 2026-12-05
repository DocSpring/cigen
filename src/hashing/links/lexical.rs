//! Where a link points when its target doesn't exist, as in a submodule that isn't checked out.

use std::path::{Path, PathBuf};

/// Where the link at `absolute` points when that doesn't exist: the path walked one component
/// at a time, each link expanded with `read_link` whether its own target exists or not (a link
/// to a link into a submodule that isn't checked out), and `..` taken from where the walk is.
/// `None` past 40 links (a loop).
pub(super) fn lexical_target(absolute: &Path) -> Option<PathBuf> {
    walk(absolute).map(|(target, _)| target)
}

/// [`lexical_target`], and every path the walk went through on the way, links expanded.
pub(super) fn walk(absolute: &Path) -> Option<(PathBuf, Vec<PathBuf>)> {
    use std::collections::VecDeque;
    use std::path::Component;
    // Each component owned, so a link's text can be put in front of the rest.
    let parts = |path: &Path| -> Vec<PathBuf> {
        path.components()
            .map(|part| PathBuf::from(part.as_os_str()))
            .collect()
    };
    let mut pending: VecDeque<PathBuf> = parts(absolute).into();
    let mut walked = PathBuf::new();
    let mut through = Vec::new();
    let mut links = 0;
    while let Some(part) = pending.pop_front() {
        match part.components().next() {
            Some(Component::ParentDir) => {
                walked.pop();
            }
            Some(Component::Normal(name)) => {
                let next = walked.join(name);
                let Ok(text) = std::fs::read_link(&next) else {
                    through.push(next.clone());
                    walked = next;
                    continue;
                };
                links += 1;
                if links > 40 {
                    return None;
                }
                for part in parts(&text).into_iter().rev() {
                    pending.push_front(part);
                }
            }
            Some(Component::CurDir) | None => {}
            // A Windows prefix starts the walk over: an absolute link.
            Some(Component::Prefix(_)) => walked = part,
            // So does the root, under the prefix the walk is on, if any.
            Some(Component::RootDir) => {
                let prefix: PathBuf = walked
                    .components()
                    .take_while(|part| matches!(part, Component::Prefix(_)))
                    .collect();
                walked = prefix.join(part);
            }
        }
    }
    Some((walked, through))
}
