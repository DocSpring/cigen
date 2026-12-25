//! Which files the search reads as programs and which as data. A program may run what it names,
//! so the search follows every name in it; a data file (`CHANGES`, a `.patch`, a `.yaml`, a
//! Markdown file) runs nothing itself. A data file a text names only as data (`scan/mentions.rs`:
//! on a line that holds no word that may run it, in a file that runs nothing it reads) is searched
//! for the environment files' names, but what it names isn't followed, and nothing in it that
//! cigen can't follow refuses the job (#780, #793). A data file a text runs (`. ci/env`,
//! `bash tools/setup`, any line of a shell script that isn't a comment) is read as a program.

use super::Scan;
use std::path::Path;

/// Extensions of files a shell, an interpreter or a task runner runs.
const PROGRAMS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "ksh",
    "dash",
    "fish",
    "csh",
    "tcsh",
    "pl",
    "pm",
    "py",
    "pyw",
    "rb",
    "rake",
    "gemspec",
    "ru",
    "js",
    "mjs",
    "cjs",
    "jsx",
    "ts",
    "mts",
    "cts",
    "tsx",
    "coffee",
    "mk",
    "ps1",
    "psm1",
    "psd1",
    "cmd",
    "bat",
    "php",
    "lua",
    "tcl",
    "awk",
    "sed",
    "r",
    "jl",
    "ex",
    "exs",
    "groovy",
    "gradle",
    "kts",
    "scala",
    "swift",
    "go",
    "java",
    "cs",
    "csx",
    "fsx",
    "vbs",
    "nu",
    "just",
    "expect",
    "exp",
    "applescript",
    "scpt",
];

/// Names of files a task runner or a package manager reads and runs, whatever their extension.
const RUNNER_FILES: &[&str] = &[
    "Makefile",
    "makefile",
    "GNUmakefile",
    "Rakefile",
    "rakefile",
    "Gemfile",
    "Brewfile",
    "justfile",
    "Justfile",
    ".justfile",
    "Taskfile.yml",
    "Taskfile.yaml",
    "taskfile.yml",
    "taskfile.yaml",
    "package.json",
    "action.yml",
    "action.yaml",
    "Dangerfile",
    "Vagrantfile",
    "Fastfile",
    "Podfile",
    "Earthfile",
    "BUILD",
    "BUILD.bazel",
    "WORKSPACE",
    "Tiltfile",
];

impl Scan<'_> {
    /// Whether the project file `relative` is data: none of a script extension (`PROGRAMS`), a
    /// task runner's file (`RUNNER_FILES` and the package managers' settings files), a `#!`
    /// line, or git's executable mode. A file cigen can't read the first bytes of, a link, and
    /// a file in a submodule count as programs.
    pub(super) fn data(&self, relative: &str) -> bool {
        let name = relative.rsplit('/').next().unwrap_or(relative);
        let extension = name
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_ascii_lowercase())
            .filter(|_| !name.starts_with('.') || name.matches('.').count() > 1);
        if extension.is_some_and(|ext| PROGRAMS.contains(&ext.as_str()))
            || RUNNER_FILES.contains(&name)
            || super::super::npm::CONFIG.contains(&name)
            || self.in_submodule(relative)
        {
            return false;
        }
        let path = Path::new(relative);
        if crate::tree::is_link(self.root, path).unwrap_or(true)
            || crate::tree::is_executable(self.root, path).unwrap_or(true)
        {
            return false;
        }
        crate::tree::read(self.root, path)
            .ok()
            .flatten()
            .is_some_and(|bytes| !bytes.starts_with(b"#!"))
    }
}
