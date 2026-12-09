//! What a glob matches through tracked symbolic links to directories (#517). `git ls-files`
//! doesn't descend through a link, so `linkdir/**` (with `linkdir -> shared/config`) listed
//! nothing, and an edit behind the link never moved the hash. Each directory link a glob could
//! reach inside is walked here: the tracked files under its target, named by their path through
//! the link (`linkdir/deep/db.yml`), are matched against the glob, and each match is listed by
//! its real path (`shared/config/deep/db.yml`), which hashes by its object ID in a full checkout
//! or a sparse one. Only matching files count (#524's review: `*.go` reaching a link to a folder
//! of TypeScript counted nothing before and must count nothing now), so a retarget, or a new or
//! changed matching file behind the link, changes the list or a digest. Excludes don't walk
//! links: one matched through a link could drop a file the include names by its own path, so
//! an exclude matches each file by its real path only, which over-matches, safely.
//!
//! A link to a file has nothing inside: `ls-files` matches its own name. Nor has one cigen
//! can't follow (dangling, a loop, out of the repository): a glob that names it is matched by
//! `ls-files` too. A link to a submodule or inside one is listed itself: it hashes by the pin.

use super::gitlinks::{Entries, Reaches};
use anyhow::Result;
use globset::GlobSet;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// How many directory links one walk follows inside another before it stops and lists the
/// link itself. A loop stops sooner, listing nothing: its target is already on the walk.
const MOST_NESTED: usize = 16;

/// What a glob reaches through links to directories.
#[derive(Debug, Default)]
pub struct Through {
    /// The files it matches there, by their real paths
    pub files: Vec<PathBuf>,
    /// Each link whose text counts in the hash (#539), `/`-separated, with its text: one the
    /// glob matched a file through, nested ones included, so adding, removing or retargeting it
    /// moves the hash even when the files were listed by their real paths already; and one
    /// that leaves the repository, when the glob's fixed folders reach inside it (`ext/**`),
    /// so a retarget reruns the job though cigen can't see behind it
    pub links: Vec<(String, String)>,
}

/// What `globs` (with `matcher`, the glob set for them) reach through the directory links among
/// `entries` that `reaches` says they could reach inside, beside the `listed` files.
pub(super) fn reached(
    base_dir: &Path,
    globs: &[String; 2],
    matcher: &GlobSet,
    reaches: Reaches,
    entries: &Entries,
    listed: &[PathBuf],
) -> Result<Through> {
    let listed: BTreeSet<&PathBuf> = listed.iter().collect();
    let candidates: Vec<PathBuf> = entries
        .links
        .iter()
        .filter(|link| !listed.contains(link) && reaches(globs, &super::slash(link)))
        .cloned()
        .collect();
    if candidates.is_empty() {
        return Ok(Through::default());
    }
    // Where they lead: in a sparse checkout, the left-out ones' texts in one fetch.
    crate::tree::prefetch_links(base_dir, &candidates)?;
    let Some(tracked) = tracked(base_dir)? else {
        return Ok(Through::default());
    };
    let mut through = Through::default();
    let mut walk = Walk {
        base_dir,
        matcher,
        entries,
        tracked: &tracked,
        out: &mut through,
        on_walk: Vec::new(),
    };
    for link in &candidates {
        walk.link(link, &super::slash(link), 0)?;
        if names_inside(globs, link) && walk.leaves_repository(link) {
            walk.count_text(link)?;
        }
    }
    through.files.sort();
    through.files.dedup();
    through.links.sort();
    through.links.dedup();
    Ok(through)
}

/// Whether the glob starts with the link's own folders (`ext/**`, `ext/*.yml`), so it names
/// what's inside the link, not just might reach it (`**/*.yml`).
fn names_inside(globs: &[String; 2], link: &Path) -> bool {
    let glob = globs[0].trim_start_matches("./");
    glob.starts_with(&format!("{}/", super::slash(link)))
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
    out: &'a mut Through,
    /// The targets of the links the walk is inside, to stop at a loop
    on_walk: Vec<String>,
}

impl Walk<'_> {
    /// The link `link` (a tracked path), reached by the name `through` (its own path, or a path
    /// through other links): the files under its target whose name through it matches.
    fn link(&mut self, link: &Path, through: &str, depth: usize) -> Result<()> {
        let Some(target) = self.directory(link) else {
            // A file, or nothing to walk: only a submodule counts, by its pin.
            if self
                .target(link)
                .is_some_and(|target| self.in_submodule(&target))
            {
                self.out.files.push(link.to_path_buf());
            }
            return Ok(());
        };
        // A loop of links (biome's `node_modules` fixtures): what's there is walked already.
        if self.on_walk.contains(&target) {
            return Ok(());
        }
        if depth >= MOST_NESTED {
            self.out.files.push(link.to_path_buf());
            return Ok(());
        }
        let found = self.out.files.len();
        self.on_walk.push(target.clone());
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
                self.out.files.push(path);
            }
        }
        self.on_walk.pop();
        // The glob matched something through this link: its text counts.
        if self.out.files.len() > found {
            self.count_text(link)?;
        }
        Ok(())
    }

    fn count_text(&mut self, link: &Path) -> Result<()> {
        if let Some(text) = crate::tree::link_text(self.base_dir, link)? {
            let text = text.to_string_lossy().replace('\\', "/");
            self.out.links.push((super::slash(link), text));
        }
        Ok(())
    }

    /// Whether `link` leads out of the repository: an absolute text, or one whose `..` climb
    /// above the project, read lexically from its text (on disk, or from git).
    fn leaves_repository(&self, link: &Path) -> bool {
        let Ok(Some(text)) = crate::tree::link_text(self.base_dir, link) else {
            return false;
        };
        if text.is_absolute() {
            return true;
        }
        let mut depth = link.components().count().saturating_sub(1) as isize;
        for part in text.components() {
            match part {
                std::path::Component::ParentDir => depth -= 1,
                std::path::Component::Normal(_) => depth += 1,
                _ => {}
            }
            if depth < 0 {
                return true;
            }
        }
        false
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
