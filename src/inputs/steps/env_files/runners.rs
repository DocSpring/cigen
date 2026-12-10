//! The files a task runner reads in the directory it runs in without being told (`Makefile`,
//! `package.json`, `rakelib/*.rake`), which the environment-file search follows (`scan.rs`).

use super::scan::Scan;
use crate::inputs::paths::resolve;
use std::path::Path;

/// Programs that read files of their own in the directory they run in.
pub(super) const RUNNERS: &[&str] = &[
    "make", "gmake", "rake", "rails", "just", "task", "npm", "pnpm", "yarn", "bun",
];

impl Scan<'_> {
    /// The files `runner` reads in `dir` without being told.
    pub(super) fn runner_files(&self, dir: &str, runner: &str) -> Vec<String> {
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
