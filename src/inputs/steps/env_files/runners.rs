//! The files a task runner reads in the directory it runs in without being told (`Makefile`,
//! `package.json`, `rakelib/*.rake`), which the environment-file search follows (`scan.rs`).

use super::make_goals::{self, Goals};
use super::npm::{self, Selection};
use super::scan::Scan;
use crate::inputs::paths::resolve;
use std::path::Path;

/// Programs that read files of their own in the directory they run in.
pub(super) const RUNNERS: &[&str] = &[
    "make", "gmake", "rake", "rails", "just", "task", "npm", "pnpm", "yarn", "bun", "npx", "pnpx",
    "bunx",
];

impl Scan<'_> {
    /// The files `runner` reads in `dir` without being told. A package manager's `package.json`
    /// files carry the scripts the text runs (`selection`, `npm.rs`), and its settings in `dir`
    /// and each directory above are read whole. A makefile carries the targets the text's
    /// `make` runs (`goals`, `make_goals.rs`).
    pub(super) fn runner_files(
        &self,
        dir: &str,
        runner: &str,
        selection: &Selection,
        goals: &Goals,
    ) -> Vec<String> {
        if npm::MANAGERS.contains(&runner) || npm::EXECUTORS.contains(&runner) {
            let mut files: Vec<String> = Vec::new();
            let mut here = Some(dir.trim_matches('/').to_string());
            while let Some(at) = here {
                files.extend(npm::CONFIG.iter().filter_map(|name| resolve(&at, name)));
                here = (!at.is_empty())
                    .then(|| at.rsplit_once('/').map_or("", |(up, _)| up).to_string());
            }
            let manifests = resolve(dir, "package.json")
                .into_iter()
                .chain(npm::members(self.root, dir));
            for manifest in manifests {
                files.extend(self.implicit(&manifest, selection));
                files.push(npm::with_selection(manifest, selection));
            }
            return files;
        }
        let names: &[&str] = match runner {
            // make reads the first of these that exists.
            "make" | "gmake" => &["GNUmakefile", "makefile", "Makefile"],
            "rake" | "rails" => &["Rakefile", "rakefile", "Rakefile.rb"],
            "just" => &["justfile", "Justfile", ".justfile"],
            "task" => &[
                "Taskfile.yml",
                "Taskfile.yaml",
                "taskfile.yml",
                "taskfile.yaml",
            ],
            _ => &["package.json"],
        };
        let mut files: Vec<String> = names.iter().filter_map(|name| resolve(dir, name)).collect();
        // make's `$(CURDIR)` is `dir`, in the makefile and every one it includes (#705's review).
        if matches!(runner, "make" | "gmake") {
            let curdir = dir.trim_matches('/');
            let goals = if self.every_make_target() {
                &None
            } else {
                goals
            };
            // make reads the first that exists. One cigen can't tell about (in a submodule, or
            // unreadable) is read, and the search goes on past it.
            let mut read = Vec::new();
            for file in files {
                let exists = match self.in_submodule(&file) {
                    true => None,
                    false => crate::tree::is_file(self.root, Path::new(&file)).ok(),
                };
                if exists != Some(false) {
                    read.push(make_goals::with_goals(
                        super::own_dirs::with_curdir(&file, curdir),
                        goals,
                    ));
                }
                if exists == Some(true) {
                    break;
                }
            }
            files = read;
        }
        // rake imports `rakelib/*.rake`, and Rails `lib/tasks/**/*.rake`.
        if matches!(runner, "rake" | "rails") {
            for tasks in ["rakelib", "lib/tasks"] {
                let Some(tasks) = resolve(dir, tasks) else {
                    continue;
                };
                let under =
                    crate::tree::files_under(self.root, Path::new(&tasks)).unwrap_or_default();
                files.extend(under.iter().map(|path| crate::pathspec::slash(path)));
            }
        }
        files
    }

    /// The files npm runs for a script `manifest` doesn't have, when `selection` may run it:
    /// `server.js` for `start` (`node server.js`), and `binding.gyp` for `install` with neither
    /// an `install` nor a `preinstall` script (`node-gyp rebuild`, which reads it and runs its
    /// `<!(…)` commands). A manifest cigen can't read may have neither.
    fn implicit(&self, manifest: &str, selection: &Selection) -> Vec<String> {
        let dir = manifest.rsplit_once('/').map_or("", |(dir, _)| dir);
        let scripts = crate::tree::read_to_string(self.root, Path::new(manifest))
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|json| {
                json.get("scripts")
                    .and_then(|value| value.as_object())
                    .cloned()
            })
            .unwrap_or_default();
        let runs = |name: &str| selection.as_ref().is_none_or(|names| names.contains(name));
        let mut files = Vec::new();
        if runs("start") && !scripts.contains_key("start") {
            files.extend(resolve(dir, "server.js"));
        }
        if runs("install")
            && !scripts.contains_key("install")
            && !scripts.contains_key("preinstall")
        {
            files.extend(resolve(dir, "binding.gyp"));
        }
        files
    }
}
