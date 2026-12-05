//! Submodules an input reaches inside. `git ls-files` lists a submodule only as its gitlink, and
//! nothing inside it, so a glob that reaches into one (`vendor/lib/**/*.c`, `vendor/lib/a.c`,
//! `**/*.c`) would list nothing there and never see the submodule's pin change. Such a glob lists
//! the gitlink itself, which hashes by its pin: a new pin reruns the job, which errs towards
//! running, as matching more always does.

use anyhow::Result;
use globset::GlobBuilder;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The submodules under `base_dir` (relative to it) that one of `globs` could match a path
/// inside.
pub(super) fn reached(base_dir: &Path, globs: &[String; 2]) -> Result<Vec<PathBuf>> {
    Ok(pins(base_dir)?
        .into_keys()
        .filter(|link| {
            let link = super::slash(link);
            globs.iter().any(|glob| could_reach(glob, &link))
        })
        .collect())
}

/// The submodules under `base_dir` that the glob's literal leading segments, before any glob
/// character, reach inside: `web/package-lock.json` reaches the submodule `web`, and
/// `**/package.json` reaches none. The patterns cigen adds count a submodule this way, so a
/// module's lockfile inside a submodule counts its pin while `**/package.json` doesn't count
/// every submodule's.
pub(super) fn reached_literally(base_dir: &Path, globs: &[String; 2]) -> Result<Vec<PathBuf>> {
    let literal: Vec<&str> = globs[0]
        .split('/')
        .filter(|segment| !segment.is_empty() && *segment != ".")
        .take_while(|segment| *segment != ".." && !segment.contains(['*', '?', '[', '{', '\\']))
        .collect();
    Ok(pins(base_dir)?
        .into_keys()
        .filter(|link| {
            let link = super::slash(link);
            let segments: Vec<&str> = link.split('/').collect();
            segments.len() < literal.len() && literal.starts_with(&segments)
        })
        .collect())
}

/// Every submodule under `base_dir` (relative to it), with the commit the index pins it to
/// (`git ls-files -s`, mode 160000).
pub fn pins(base_dir: &Path) -> Result<BTreeMap<PathBuf, String>> {
    // Outside git, or without git, there are no submodules.
    let Ok(output) = crate::git::command(base_dir)
        .args(["ls-files", "-s", "-z"])
        .output()
    else {
        return Ok(BTreeMap::new());
    };
    if !output.status.success() {
        return Ok(BTreeMap::new());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(stdout
        .split('\0')
        .filter_map(|entry| {
            let (fields, name) = entry.split_once('\t')?;
            let sha = fields.strip_prefix("160000 ")?.split(' ').next()?;
            Some((PathBuf::from(name), sha.to_string()))
        })
        .collect())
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
