//! Paths through a symbolic link, which cigen can't place: a `..` after a link goes back from
//! where it leads, not from its name, and a link the job made may lead anywhere (#560 review).

use super::Walk;
use crate::inputs::paths::{pops_a_link, resolve_each, words};
use std::collections::BTreeSet;
use std::path::Path;

impl Walk<'_> {
    /// Why one string of a step can't be placed for a symbolic link, if it can't. `made` are the
    /// links the step makes, as written: from here on each is a link, in this step and the
    /// job's later ones, read from each directory in `dirs`. `links` are where the step's links
    /// lead (`Carried::links`), `targets` its `cd` and `pushd` targets.
    pub(super) fn through_a_link(
        &self,
        root: &Path,
        dirs: &BTreeSet<String>,
        made: &[String],
        links: &[String],
        targets: &[&String],
        text: &str,
    ) -> Option<String> {
        let mut outside = self.outside_written.borrow_mut();
        // A link text is read where its link lives, which this step's links don't reach.
        let earlier = outside.made_links.clone();
        for name in made {
            for dir in dirs {
                let names = resolve_each(dir, name);
                outside.made_links.extend(names);
            }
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
