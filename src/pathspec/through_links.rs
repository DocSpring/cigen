//! What a glob matches through tracked symbolic links to directories (#517). `git ls-files`
//! doesn't descend through a link, so `linkdir/**` (with `linkdir -> shared/config`) listed
//! nothing, and an edit behind the link never moved the hash. Each directory link a glob could
//! reach inside is walked here: the tracked files under its target, named by their path through
//! the link (`linkdir/deep/db.yml`), are matched against the glob, and each match is listed by
//! its real path (`shared/config/deep/db.yml`), which hashes by its object ID in a full checkout
//! or a sparse one. Only matching files count (#524's review: `*.go` reaching a link to a folder
//! of TypeScript counted nothing before and must count nothing now), so a retarget, or a new or
//! changed matching file behind the link, changes the list or a digest. An exclude goes through
//! the same walk, so it drops files behind a link as it does elsewhere.
//!
//! A link to a file has nothing inside: `ls-files` matches its own name. A link to a submodule
//! or inside one, or one cigen can't follow (dangling, a loop, out of the repository), is listed
//! itself, as before: it hashes by its text and what it reaches, erring towards running.

use super::gitlinks::{Entries, Reaches};
use anyhow::Result;
use globset::GlobSet;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// How many directory links one walk follows inside another before it stops: a loop of links
/// is listed as the link instead.
const MOST_NESTED: usize = 16;

/// What `globs` (with `matcher`, the glob set for them) reach through the directory links among
/// `entries` that `reaches` says they could reach inside, beside the `listed` files.
pub(super) fn reached(
    base_dir: &Path,
    globs: &[String; 2],
    matcher: &GlobSet,
    reaches: Reaches,
    entries: &Entries,
    listed: &[PathBuf],
) -> Result<Vec<PathBuf>> {
    let listed: BTreeSet<&PathBuf> = listed.iter().collect();
    let candidates: Vec<PathBuf> = entries
        .links
        .iter()
        .filter(|link| !listed.contains(link) && reaches(globs, &super::slash(link)))
        .cloned()
        .collect();
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    // Where they lead: in a sparse checkout, the left-out ones' texts in one fetch.
    crate::tree::prefetch_links(base_dir, &candidates)?;
    let Some(tracked) = tracked(base_dir)? else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    let mut walk = Walk {
        base_dir,
        matcher,
        entries,
        tracked: &tracked,
        out: &mut out,
    };
    for link in &candidates {
        walk.link(link, &super::slash(link), 0)?;
    }
    Ok(out)
}

/// Every tracked file and link of the project, `/`-separated and sorted, from the listing.
fn tracked(base_dir: &Path) -> Result<Option<Vec<String>>> {
    let globs = super::globs("**")?;
    Ok(
        super::tracked_names(base_dir, "**", &globs, false)?.map(|names| {
            let mut names: Vec<String> = names
                .into_iter()
                .filter_map(|name| String::from_utf8(name).ok())
                .collect();
            names.sort();
            names
        }),
    )
}

struct Walk<'a> {
    base_dir: &'a Path,
    matcher: &'a GlobSet,
    entries: &'a Entries,
    tracked: &'a [String],
    out: &'a mut Vec<PathBuf>,
}

impl Walk<'_> {
    /// The link `link` (a tracked path), reached by the name `through` (its own path, or a path
    /// through other links): the files under its target whose name through it matches.
    fn link(&mut self, link: &Path, through: &str, depth: usize) -> Result<()> {
        let Some(target) = self.directory(link) else {
            // A file, or nothing inside a directory to walk: a file link's name is matched
            // where it's listed; anything else is the link itself.
            if self.unfollowable(link) {
                self.out.push(link.to_path_buf());
            }
            return Ok(());
        };
        if depth >= MOST_NESTED {
            self.out.push(link.to_path_buf());
            return Ok(());
        }
        let prefix = if target.is_empty() {
            String::new()
        } else {
            format!("{target}/")
        };
        let start = self
            .tracked
            .partition_point(|file| file.as_str() < prefix.as_str());
        let under: Vec<String> = self.tracked[start..]
            .iter()
            .take_while(|file| file.starts_with(&prefix))
            .cloned()
            .collect();
        for file in under {
            let name = format!("{through}/{}", &file[prefix.len()..]);
            let path = PathBuf::from(&file);
            if self.entries.links.contains(&path) && self.directory(&path).is_some() {
                self.link(&path, &name, depth + 1)?;
            } else if self.matcher.is_match(&name) {
                self.out.push(path);
            }
        }
        Ok(())
    }

    /// The directory `link` leads to, relative to the project and `/`-separated ("" for the
    /// root), when it's a directory git tracks files in: not a submodule or inside one.
    fn directory(&self, link: &Path) -> Option<String> {
        let target = self.target(link)?;
        if self.in_submodule(&target) {
            return None;
        }
        crate::tree::is_dir(self.base_dir, &target)
            .unwrap_or(false)
            .then(|| super::slash(&target))
    }

    /// Whether `link` can't be walked yet isn't a file link: a submodule, a path inside one,
    /// or a target cigen can't follow. Listed itself, it hashes by its text and what it reaches.
    fn unfollowable(&self, link: &Path) -> bool {
        match self.target(link) {
            Some(target) => {
                self.in_submodule(&target)
                    || !crate::tree::is_file(self.base_dir, &target).unwrap_or(false)
            }
            None => true,
        }
    }

    fn in_submodule(&self, target: &Path) -> bool {
        self.entries.pins.keys().any(|pin| target.starts_with(pin))
    }

    /// Where `link` leads, relative to the project: on disk, or from git where a sparse
    /// checkout left it out. `None` when it leaves the project or can't be followed.
    fn target(&self, link: &Path) -> Option<PathBuf> {
        // tree: the project root itself
        let root = self.base_dir.canonicalize().ok()?;
        let absolute = root.join(link);
        // tree: where a link on disk leads
        let target = match absolute.canonicalize() {
            Ok(target) => target,
            Err(_) => crate::hashing::resolve_path(&root, &absolute).ok()??,
        };
        target.strip_prefix(&root).ok().map(Path::to_path_buf)
    }
}
