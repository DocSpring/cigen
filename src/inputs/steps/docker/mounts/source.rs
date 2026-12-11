//! The project files a mounted source gives a container, for every route into one (`docker run`,
//! compose, a job's container and services, `docker cp`).

use super::super::super::Walk;
use super::place::{Place, place};
use crate::inputs::paths::resolve_dir_each;
use std::collections::BTreeSet;
use std::path::Path;

impl Walk<'_> {
    /// The project files a container is given when `source` is mounted, from each of `dirs`:
    /// placed with the step's rules (`place`); a source cigen can't place, or one that may hold
    /// the checkout, climbs out of the project or goes through a link out of it, makes the job
    /// always run. Compose's bind mounts come here too, from the compose project's folder.
    pub(in crate::inputs::steps) fn mount_source(&mut self, source: &str, dirs: &BTreeSet<String>) {
        let source = match place(source, &self.rules) {
            Place::Project(path) => path,
            Place::Outside => return,
            Place::Unknown(why) => {
                self.unplaced.insert(why);
                return;
            }
        };
        let paths: BTreeSet<String> = dirs
            .iter()
            .flat_map(|dir| resolve_dir_each(dir, &source))
            .collect();
        if paths.is_empty() {
            self.unplaced.insert(format!(
                "`{source}`, a container mount that climbs out of the project"
            ));
            return;
        }
        let Some(root) = self.root else {
            return;
        };
        // A committed link the mount goes through leads where Docker mounts from: out of the
        // project, it may hold the checkout (`up -> ..`); a `..` after one climbs from where
        // it leads.
        let made = BTreeSet::new();
        if dirs
            .iter()
            .any(|dir| crate::inputs::paths::pops_a_link(root, dir, &source, &made))
        {
            self.unplaced.insert(format!(
                "`{source}`, a container mount with a `..` after a symbolic link"
            ));
            return;
        }
        if let Some(link) = paths
            .iter()
            .find_map(|path| super::super::super::links_out::link_out_of(root, path))
        {
            self.unplaced.insert(format!(
                "`{source}`, a container mount through `{link}`, a symbolic link out of the project"
            ));
            return;
        }
        // A folder or file the commit doesn't have was made by an earlier step, from what
        // the job's inputs hold; one it has counts whole.
        for path in paths {
            match crate::tree::files_under(root, Path::new(&path)) {
                Ok(files) => {
                    for file in files {
                        let file = crate::pathspec::slash(&file);
                        let counted = self.submodule_holding(&file).unwrap_or(file);
                        self.files.insert(counted);
                    }
                }
                Err(error) => {
                    self.unplaced.insert(format!("`{path}`: {error}"));
                }
            }
        }
    }
}
