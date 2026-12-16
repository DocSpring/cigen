//! A named build context that is a project folder (`--build-context lib=lib`, the action's
//! `build-contexts`, #835): its files are inputs, as the main context's are, found from each
//! directory the build may run in. When every use of the name in the build's Dockerfiles is a
//! `COPY --from=<name>` of literal paths (`dockerfile::copied_from`), only those paths are hashed,
//! with the folder's `.dockerignore`; a path that is a link, holds one or doesn't exist keeps the
//! whole folder hashed, since BuildKit's copy of a link isn't something cigen models.

use super::dockerfile::copied_from;
use crate::inputs::paths::resolve_dir_each;
use crate::inputs::steps::Walk;
use std::collections::BTreeSet;
use std::path::Path;

impl Walk<'_> {
    /// Hashes the named context `name` (`value`, a folder) of a build that runs from `dirs` with
    /// `dockerfiles`.
    pub(super) fn named_context(
        &mut self,
        root: &Path,
        name: &str,
        value: &str,
        dirs: &BTreeSet<String>,
        dockerfiles: &[String],
        build_args: &super::dockerfile::BuildArgs,
    ) {
        if super::unreadable(value) {
            self.unplaced.insert(format!(
                "`{name}={value}`, a named build context cigen can't read"
            ));
            return;
        }
        let folders: BTreeSet<String> = (dirs.iter())
            .flat_map(|dir| resolve_dir_each(dir, value))
            .collect();
        let mut found = false;
        for folder in &folders {
            match crate::tree::is_dir(root, Path::new(folder)) {
                Ok(true) => found = true,
                Ok(false) => continue,
                Err(error) => {
                    self.unplaced.insert(format!("`{folder}`: {error}"));
                    return;
                }
            }
            // A build argument may name the context (`FROM $BASE` is refused, but one used
            // where cigen doesn't look is possible): any that mentions it keeps it whole.
            let named = (build_args.args.values().flatten()).any(|value| value.contains(name));
            let narrowed = (!named)
                .then(|| self.copied_paths(root, name, folder, dockerfiles))
                .flatten();
            let listed = match narrowed {
                Some(paths) => Ok(paths),
                None => crate::tree::files_under(root, Path::new(folder)).map(|paths| {
                    paths
                        .iter()
                        .map(|path| crate::pathspec::slash(path))
                        .collect()
                }),
            };
            match listed {
                Ok(paths) => {
                    for path in paths {
                        let counted = self.submodule_holding(&path).unwrap_or(path);
                        self.files.insert(counted);
                    }
                }
                Err(error) => {
                    self.unplaced.insert(format!("`{folder}`: {error}"));
                }
            }
        }
        if !found {
            self.unplaced.insert(format!(
                "`{name}={value}`, a named build context that isn't a folder in the project"
            ));
        }
    }

    /// The files of `folder`, the context `name`, that `dockerfiles` copy, with its
    /// `.dockerignore`; `None` when they must all count.
    fn copied_paths(
        &self,
        root: &Path,
        name: &str,
        folder: &str,
        dockerfiles: &[String],
    ) -> Option<Vec<String>> {
        if dockerfiles.is_empty() {
            return None;
        }
        let mut sources = BTreeSet::new();
        for dockerfile in dockerfiles {
            let text = crate::tree::read_to_string(root, Path::new(dockerfile)).ok()??;
            sources.extend(copied_from(&text, name)?);
        }
        let inside = |source: &str| match folder {
            "" | "." => source.to_string(),
            folder => format!("{folder}/{source}"),
        };
        let mut paths = Vec::new();
        for source in &sources {
            let path = inside(source);
            // A link at, above or under the source: BuildKit's copy of it isn't modelled.
            let links = crate::tree::links_under(root, Path::new(&path)).ok()?;
            if !links.is_empty() || crate::tree::is_link(root, Path::new(&path)).ok()? {
                return None;
            }
            if crate::tree::is_file(root, Path::new(&path)).ok()? {
                paths.push(path);
            } else if crate::tree::is_dir(root, Path::new(&path)).ok()? {
                let under = crate::tree::files_under(root, Path::new(&path)).ok()?;
                paths.extend(under.iter().map(|path| crate::pathspec::slash(path)));
            } else {
                return None;
            }
        }
        let ignore = inside(".dockerignore");
        if crate::tree::is_file(root, Path::new(&ignore)).ok()? {
            paths.push(ignore);
        }
        Some(paths)
    }
}
