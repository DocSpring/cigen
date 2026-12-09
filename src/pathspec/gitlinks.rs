//! Submodules an input reaches inside. `git ls-files` lists a submodule only as its gitlink, and
//! nothing inside it, so a glob that reaches into one (`vendor/lib/**/*.c`, `vendor/lib/a.c`,
//! `**/*.c`) would list nothing there and never see the submodule's pin change. Such a glob lists
//! the gitlink itself, which hashes by its pin: a new pin reruns the job, which errs towards
//! running, as matching more always does.

use anyhow::{Context, Result, bail};
use globset::GlobBuilder;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Whether a pattern's globs count the submodule at a path: [`reaches_inside`] for a pattern the
/// user wrote, [`reaches_literally`] for one cigen adds.
pub(super) type Reaches = fn(&[String; 2], &str) -> bool;

/// Whether one of `globs` could match a path inside the submodule `link`, or the submodule
/// itself.
pub(super) fn reaches_inside(globs: &[String; 2], link: &str) -> bool {
    globs.iter().any(|glob| could_reach(glob, link))
}

/// [`reaches_inside`], ignoring case (ASCII, as git's `icase` does): a glob that names the
/// submodule in another case reaches it on Windows and macOS.
pub(super) fn reaches_inside_ignoring_case(globs: &[String; 2], link: &str) -> bool {
    let lower = [globs[0].to_ascii_lowercase(), globs[1].to_ascii_lowercase()];
    reaches_inside(&lower, &link.to_ascii_lowercase())
}

/// Whether the glob's literal leading segments, before any glob character, reach inside the
/// submodule `link`: `web/package-lock.json` reaches `web`, and `**/package.json` reaches
/// nothing. The patterns cigen adds count a submodule this way, so a module's lockfile inside a
/// submodule counts its pin while `**/package.json` doesn't count every submodule's.
pub(super) fn reaches_literally(globs: &[String; 2], link: &str) -> bool {
    let literal: Vec<&str> = globs[0]
        .split('/')
        .filter(|segment| !segment.is_empty() && *segment != ".")
        .take_while(|segment| *segment != ".." && !segment.contains(['*', '?', '[', '{', '\\']))
        .collect();
    let segments: Vec<&str> = link.split('/').collect();
    segments.len() < literal.len() && literal.starts_with(&segments)
}

/// The submodules and symbolic links in the git checkout at `base_dir` (relative to it) that
/// `globs` count. `git ls-files` doesn't descend through a tracked link any more than into a
/// submodule, so `linkdir/**` (with `linkdir -> shared/config`) listed nothing, and a change to
/// a file behind the link never moved the hash (#517). A glob that reaches inside a link lists
/// the link itself, which hashes by its text, where it leads and every tracked file the
/// directory there reaches (`hashing/links.rs`), in a full checkout or a sparse one: more than
/// the glob matches, which errs towards running, as a submodule's pin does. A link to a file has
/// nothing inside it: `ls-files` matches its own name, so it isn't counted here, or every `**`
/// glob would reach every file link in the repository. A link the glob already `listed` (its
/// own name matched) is hashed with everything it reaches already.
pub(super) fn reached(
    base_dir: &Path,
    globs: &[String; 2],
    reaches: Reaches,
    listed: &[PathBuf],
) -> Result<Vec<PathBuf>> {
    let entries = entries(base_dir)?;
    let listed: std::collections::BTreeSet<&PathBuf> = listed.iter().collect();
    let candidates: Vec<PathBuf> = entries
        .links
        .iter()
        .filter(|link| !listed.contains(link) && reaches(globs, &super::slash(link)))
        .cloned()
        .collect();
    // Where they lead: in a sparse checkout, the left-out ones' texts in one fetch.
    if !candidates.is_empty() {
        crate::tree::prefetch_links(base_dir, &candidates)?;
    }
    let links = candidates
        .into_iter()
        .filter(|link| not_a_file(base_dir, link, &entries.pins));
    Ok(entries
        .pins
        .keys()
        .filter(|pin| reaches(globs, &super::slash(pin)))
        .cloned()
        .chain(links)
        .collect())
}

/// Whether the link `link` (relative to `base_dir`) could have something inside it: it leads to
/// a directory, a submodule or a path inside one, or nowhere cigen can follow (left as an input,
/// erring towards running). Read on disk, or from git where a sparse checkout left it out.
fn not_a_file(base_dir: &Path, link: &Path, pins: &BTreeMap<PathBuf, String>) -> bool {
    // tree: the project root itself
    let Ok(root) = base_dir.canonicalize() else {
        return true;
    };
    let absolute = root.join(link);
    // tree: where a link on disk leads
    let target = match absolute.canonicalize() {
        Ok(target) => target,
        Err(_) => match crate::hashing::resolve_path(&root, &absolute) {
            Ok(Some(target)) => target,
            _ => return true,
        },
    };
    let Ok(inside) = target.strip_prefix(&root) else {
        return true;
    };
    pins.keys().any(|pin| inside.starts_with(pin))
        || crate::tree::is_dir(&root, inside).unwrap_or(true)
}

/// Outside git there's no index to read a submodule's pin from, so a project whose
/// `.gitmodules` lists a submodule can't be hashed at all: an input could reach the submodule
/// in many ways (a glob, a file a step names, a link, a local action), and missing its pin would
/// skip a job whatever the pin. Without `.gitmodules`, hashing outside git works as usual.
pub(crate) fn refuse_outside_git(base_dir: &Path) -> Result<()> {
    let Ok(text) = std::fs::read_to_string(base_dir.join(".gitmodules")) else {
        return Ok(());
    };
    if let Some(path) = gitmodules_paths(&text).next() {
        bail!(
            "this isn't a git checkout, so cigen can't read the commits its submodules are pinned to (.gitmodules lists `{path}`): hash it in a git checkout"
        );
    }
    Ok(())
}

/// The `path = ...` values in a `.gitmodules` file.
fn gitmodules_paths(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter_map(|line| {
        let (key, value) = line.trim().split_once('=')?;
        (key.trim() == "path").then(|| value.trim().trim_matches('"'))
    })
}

/// The index's submodules and symbolic links, from one `git ls-files -s`.
#[derive(Debug, Clone, Default)]
pub(super) struct Entries {
    /// Each submodule (mode 160000) and the commit it's pinned to
    pub pins: BTreeMap<PathBuf, String>,
    /// Each symbolic link (mode 120000)
    pub links: Vec<PathBuf>,
}

/// Every submodule in the git checkout at `base_dir` (relative to it), with the commit the
/// index pins it to (`git ls-files -s`, mode 160000). Outside git there are none, unless
/// `.gitmodules` lists one ([`refuse_outside_git`]); any other failure, git missing included, is
/// an error, as for any glob. Read once inside a [`super::Snapshot`].
pub fn pins(base_dir: &Path) -> Result<BTreeMap<PathBuf, String>> {
    Ok(entries(base_dir)?.pins)
}

/// [`Entries`] at `base_dir`, read once inside a [`super::Snapshot`].
fn entries(base_dir: &Path) -> Result<Entries> {
    super::snapshot::pins(base_dir, || read_entries(base_dir))
}

/// [`entries`], from git.
fn read_entries(base_dir: &Path) -> Result<Entries> {
    let output = crate::git::command(base_dir)
        .args(["ls-files", "-s", "-z"])
        // Untranslated, so "not a git repository" can be recognised.
        .env("LC_ALL", "C")
        .output()
        .context("running git ls-files -s to find submodules")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("not a git repository") {
            refuse_outside_git(base_dir)?;
            return Ok(Entries::default());
        }
        bail!("git ls-files -s failed: {}", stderr.trim());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut entries = Entries::default();
    for entry in stdout.split('\0') {
        let Some((fields, name)) = entry.split_once('\t') else {
            continue;
        };
        if let Some(sha) = fields
            .strip_prefix("160000 ")
            .and_then(|rest| rest.split(' ').next())
        {
            entries.pins.insert(PathBuf::from(name), sha.to_string());
        } else if fields.starts_with("120000 ") {
            entries.links.push(PathBuf::from(name));
        }
    }
    Ok(entries)
}

/// The submodule holding `path` (relative to `base_dir`, or the submodule itself) when it isn't
/// checked out (its directory empty or gone), so nothing inside it can be read.
pub fn unchecked_submodule(base_dir: &Path, path: &str) -> Option<String> {
    let path = path.trim_end_matches('/');
    pins(base_dir).ok()?.into_keys().find_map(|link| {
        let link = super::slash(&link);
        let inside = path
            .strip_prefix(link.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        let empty = std::fs::read_dir(base_dir.join(&link))
            .map_or(true, |mut entries| entries.next().is_none());
        (inside && empty).then_some(link)
    })
}

/// Whether `glob` could match a path inside the directory `link`: each of the link's segments
/// matches the glob's segment there, and the glob goes on past them, or a `**` comes first.
/// A glob with a brace (whose alternatives could hold a `/`) counts as reaching it.
fn could_reach(glob: &str, link: &str) -> bool {
    if glob.contains('{') {
        return true;
    }
    // A `..` could step back into the submodule from anywhere: count it as reaching. Empty and
    // `.` segments name nothing, as git reads a path.
    if glob.split('/').any(|segment| segment == "..") {
        return true;
    }
    let mut segments = glob.split('/').filter(|s| !s.is_empty() && *s != ".");
    for part in link.split('/') {
        match segments.next() {
            None => return false,
            Some("**") => return true,
            Some(segment) => {
                let matches = GlobBuilder::new(segment)
                    .literal_separator(true)
                    .backslash_escape(true)
                    .build()
                    .map(|glob| glob.compile_matcher().is_match(part))
                    // A segment globset can't read counts as matching: it errs towards running.
                    .unwrap_or(true);
                if !matches {
                    return false;
                }
            }
        }
    }
    segments.next().is_some()
}

#[cfg(test)]
mod tests {
    use super::could_reach;

    #[test]
    fn which_globs_reach_inside_a_submodule() {
        for (glob, reaches) in [
            ("vendor/lib/**/*.c", true),
            ("vendor/lib/src/a.c", true),
            ("**/*.c", true),
            ("vendor/*/src/**", true),
            ("vendor/{lib,other}/a.c", true),
            ("vendor/lib", false),
            ("vendor/other/**", false),
            ("src/**", false),
            ("vendor/*.c", false),
            ("vendor/other/../lib/src/a.c", true),
            ("vendor//lib/src/a.c", true),
            ("vendor/./lib/src/a.c", true),
            ("./vendor/lib/a.c", true),
        ] {
            assert_eq!(could_reach(glob, "vendor/lib"), reaches, "{glob}");
        }
    }
}
