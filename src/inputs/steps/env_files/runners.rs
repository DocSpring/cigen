//! The files a task runner reads in the directory it runs in without being told (`Makefile`,
//! `package.json`, `rakelib/*.rake`), which the environment-file search follows (`scan.rs`).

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
    /// and each directory above are read whole.
    pub(super) fn runner_files(
        &self,
        dir: &str,
        runner: &str,
        selection: &Selection,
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
            files.extend(manifests.map(|path| npm::with_selection(path, selection)));
            return files;
        }
        let names: &[&str] = match runner {
            "make" | "gmake" => &["Makefile", "makefile", "GNUmakefile"],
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
}
