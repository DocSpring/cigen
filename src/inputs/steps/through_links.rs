//! Paths through a symbolic link, which cigen can't place: a `..` after a link goes back from
//! where it leads, not from its name, and a link the job made may lead anywhere (#560 review).

use super::Walk;
use crate::inputs::paths::{Made, pops_a_link, resolve_each, words};
use std::collections::BTreeSet;
use std::path::Path;

impl Walk<'_> {
    /// Why one string of a step can't be placed for a symbolic link, if it can't. `made` are the
    /// links the step makes, named or copied, as written: from here on each is a link, in this
    /// step and the job's later ones, read from each directory in `dirs`. `links` are where the step's links
    /// lead (`Carried::links`), `targets` its `cd` and `pushd` targets.
    pub(super) fn through_a_link(
        &self,
        root: &Path,
        dirs: &BTreeSet<String>,
        made: &[Made],
        links: &[String],
        targets: &[&String],
        text: &str,
    ) -> Option<String> {
        let mut outside = self.outside_written.borrow_mut();
        // A link text is read where its link lives, which this step's links don't reach.
        let earlier = outside.made_links.clone();
        for entry in made {
            let found = made_by(root, dirs, entry, &outside.made_links);
            outside.made_links.extend(found);
        }
        let made_links = outside.made_links.clone();
        drop(outside);
        let through = |path: &str, made: &BTreeSet<String>| {
            dirs.iter().any(|dir| pops_a_link(root, dir, path, made))
        };
        let path = (links.iter().map(String::as_str))
            .find(|path| through(path, &earlier))
            .or_else(|| {
                (targets.iter().map(|target| target.as_str()))
                    .chain(words(text))
                    .find(|path| through(path, &made_links))
            })?;
        let why = if through(path, &BTreeSet::new()) {
            "a `..` after a symbolic link"
        } else {
            "a path through a symbolic link the job made"
        };
        Some(format!("`{path}`, {why}"))
    }
}

/// The links one entry of `Carried::made` leaves, as lowercased project paths, read from each
/// directory in `dirs`. A copy leaves one where each source lands when that source is a link
/// (one in `links`, the job's, or one the checkout has; a failed question counts as one), or
/// one for each link, the job's or the checkout's, under a source folder (`cp -a dir out`).
fn made_by(
    root: &Path,
    dirs: &BTreeSet<String>,
    entry: &Made,
    links: &BTreeSet<String>,
) -> Vec<String> {
    let mut found = Vec::new();
    for dir in dirs {
        match entry {
            Made::Link(name) => found.extend(resolve_each(dir, name)),
            Made::Copy {
                sources,
                onto,
                into,
            } => {
                for source in sources.iter().flat_map(|source| resolve_each(dir, source)) {
                    let lower = source.to_lowercase();
                    let mut under: Vec<String> = (links.iter())
                        .filter_map(|link| {
                            if *link == lower {
                                Some(String::new())
                            } else {
                                link.strip_prefix(&format!("{lower}/"))
                                    .map(|rest| format!("/{rest}"))
                            }
                        })
                        .collect();
                    // The checkout's links, the source or under it (#587 review); a failed
                    // question counts as the source being one.
                    let source_path = Path::new(&source);
                    match crate::tree::links_under(root, source_path) {
                        Ok(found) => under.extend(found),
                        Err(_) => under.push(String::new()),
                    }
                    if crate::tree::is_link(root, source_path).unwrap_or(true) {
                        under.push(String::new());
                    }
                    if under.is_empty() {
                        continue;
                    }
                    let name = source.rsplit('/').next().unwrap_or(&source);
                    let lands = (onto.iter().flat_map(|onto| resolve_each(dir, onto)))
                        .chain(into.iter().flat_map(|into| {
                            let path = match into.trim_end_matches('/') {
                                "" | "." => name.to_string(),
                                into => format!("{into}/{name}"),
                            };
                            resolve_each(dir, &path)
                        }))
                        .collect::<Vec<_>>();
                    for land in lands {
                        found.extend(under.iter().map(|rest| format!("{land}{rest}")));
                    }
                }
            }
        }
    }
    found.into_iter().map(|path| path.to_lowercase()).collect()
}
