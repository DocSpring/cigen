//! Toolchain pins in the directories a job's steps run in (#701). mise, asdf and the setup
//! actions read a version file from the working directory upward, so a step in `mobile` installs
//! what `mobile/mise.toml` pins. The root's pins are counted for every job (`derive`); these add
//! each pin in a directory a step is placed in (a step's `working-directory`, an action's
//! `working_directory`, `defaults.run.working-directory`) or in one between it and the root.
//! A pin no step reads costs a rerun; a pin a step reads that isn't counted, a false skip.

use super::narrow::Narrowing;
use super::{TOOLCHAIN_PINS, families};
use anyhow::Result;
use std::collections::BTreeSet;
use std::path::Path;

/// Adds to `files` each toolchain pin in a directory of `dirs`, or one above it short of the
/// root, that the job's toolchains (`narrowing`) hash. A pin any toolchain may use (`mise.toml`)
/// counts whole.
pub(super) fn add(
    project_root: &Path,
    dirs: &BTreeSet<String>,
    narrowing: &Narrowing,
    files: &mut BTreeSet<String>,
) -> Result<()> {
    for dir in ancestors(dirs) {
        for pin in TOOLCHAIN_PINS {
            if !families::SHARED_PINS.contains(pin) && !narrowing.hashes(pin) {
                continue;
            }
            let path = format!("{dir}/{pin}");
            if crate::tree::is_file(project_root, Path::new(&path))? {
                files.insert(path);
            }
        }
    }
    Ok(())
}

/// Each of `dirs` and every directory between it and the root, the root left out.
pub(super) fn ancestors(dirs: &BTreeSet<String>) -> BTreeSet<String> {
    let mut each = BTreeSet::new();
    for dir in dirs {
        let mut at = String::new();
        for part in dir
            .split('/')
            .filter(|part| !part.is_empty() && *part != ".")
        {
            if !at.is_empty() {
                at.push('/');
            }
            at.push_str(part);
            each.insert(at.clone());
        }
    }
    each
}
