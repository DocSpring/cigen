//! Paths through a symbolic link, which cigen can't place: a `..` after a link goes back from
//! where it leads, not from its name, and a link the job made may lead anywhere (#560 review).

use super::Walk;
use crate::inputs::paths::{
    ANYWHERE, Made, ROOT, pops_a_link, resolve_dir_each, resolve_each, words,
};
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
        // Where an unread step's links may be reaches only the job's later steps: its own words
        // (the link's name) are what cigen couldn't read (#999).
        let mut later = Vec::new();
        for entry in made {
            // A trusted step's extraction is what its `trust_inputs` reason vouches for.
            if matches!(entry, Made::Extract(_)) && self.lenient() {
                continue;
            }
            let found = made_by(root, dirs, entry, &outside.made_links);
            match entry {
                Made::Unread(_) => later.extend(found),
                _ => outside.made_links.extend(found),
            }
        }
        let mut made_links = outside.made_links.clone();
        outside.made_links.extend(later);
        drop(outside);
        // Anywhere reaches the job's later steps: within this one nothing may follow a write
        // (#500), and the step's own words (the copy's source, a URL) were read before it.
        if !earlier.contains(ANYWHERE) {
            made_links.remove(ANYWHERE);
        }
        let through = |path: &str, made: &BTreeSet<String>| {
            dirs.iter().any(|dir| pops_a_link(root, dir, path, made))
        };
        // A word that names a link an earlier step made reads or writes where it leads
        // (`ln -s /etc/hosts h`, then `echo x > h`; #999's review). Within the step that made it
        // nothing may follow the write, and its own words name it.
        let names_a_link = |path: &str| {
            dirs.iter().any(|dir| {
                (resolve_each(dir, path).iter()).any(|name| earlier.contains(&name.to_lowercase()))
            })
        };
        let path = (links.iter().map(String::as_str))
            .find(|path| through(path, &earlier))
            .or_else(|| {
                (targets.iter().map(|target| target.as_str()))
                    .chain(words(text).flat_map(|word| std::iter::once(word).chain(attached(word))))
                    .find(|path| through(path, &made_links) || names_a_link(path))
            })?;
        let why = if through(path, &BTreeSet::new()) {
            "a `..` after a symbolic link"
        } else {
            crate::inputs::paths::THROUGH_LINK
        };
        Some(format!("`{path}`, {why}"))
    }
}

/// The value a short option may hold after its letter (`-oup4/q.log`), which may be a path; a
/// long option's value after `=` is a word of its own ([`words`]).
fn attached(word: &str) -> Option<&str> {
    word.strip_prefix('-')
        .filter(|rest| !rest.starts_with('-'))
        .and_then(|rest| rest.char_indices().nth(1))
        .map(|(at, _)| &word[1 + at..])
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
            Made::Unread(place) => {
                let places = resolve_dir_each(dir, place);
                if place.is_empty() || places.is_empty() || places.iter().any(String::is_empty) {
                    found.push(ANYWHERE.to_string());
                } else {
                    found.extend(places);
                }
            }
            // Anything under where an archive lands may be a link it held (#588); the root, or
            // a place cigen can't tell, is anywhere.
            // One outside the project (`-C /tmp/u`) makes no project path a link.
            Made::Extract(Some(into))
                if (into.starts_with('/') && !into.starts_with(ROOT)) || into.starts_with('~') => {}
            Made::Extract(into) => {
                let places = into.as_ref().map(|into| resolve_dir_each(dir, into));
                match places {
                    Some(places) if !places.is_empty() => {
                        found.extend((places.into_iter()).map(|place| {
                            if place.is_empty() {
                                ANYWHERE.to_string()
                            } else {
                                place
                            }
                        }))
                    }
                    _ => found.push(ANYWHERE.to_string()),
                }
            }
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
                    if [onto, into]
                        .iter()
                        .any(|place| place.as_deref() == Some(ANYWHERE))
                    {
                        found.push(ANYWHERE.to_string());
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
