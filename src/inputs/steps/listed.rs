//! Globs a step lists (`compgen -G`): whether a tracked file matches one decides what the step
//! does, so the job's inputs hash what each matches, from every directory the step may be in.

use super::Walk;
use std::collections::BTreeSet;

impl Walk<'_> {
    /// Adds each glob in `listed`, from each directory in `dirs`, to the job's patterns.
    pub(super) fn listed_globs(&mut self, listed: &[String], dirs: &BTreeSet<String>) {
        for glob in listed {
            let glob = glob.trim_start_matches("./");
            for dir in dirs {
                self.patterns.insert(match dir.as_str() {
                    "" => glob.to_string(),
                    dir => format!("{dir}/{glob}"),
                });
            }
        }
    }
}
