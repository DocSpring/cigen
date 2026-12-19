//! The files a script's words name: each word, from every directory the script may be in, that
//! is a tracked file (through links inside the project; a submodule's by its pin).

use super::super::Walk;
use crate::inputs::paths::{resolve_each, words};
use std::collections::BTreeSet;
use std::path::Path;

impl Walk<'_> {
    /// Every tracked file `text` (read as `tokens`) names from `dirs`; with `unread` (a trusted
    /// or set-aside step cigen couldn't read, and the directories it may be in), the directories
    /// it names too. `script` says it's a step's `run`.
    pub(super) fn named_files(
        &mut self,
        root: &Path,
        text: &str,
        tokens: &[String],
        unread: Option<&BTreeSet<String>>,
        dirs: &BTreeSet<String>,
        script: bool,
    ) {
        let shell = tokens.iter().flat_map(|token| words(token));
        // A whole shell word too: a quoted name may hold a space (`"tools/a b.sh"`).
        let whole = tokens.iter().map(String::as_str);
        let spoken: BTreeSet<&str> = shell.chain(whole).collect();
        if let Some(here) = unread {
            // The directories leave the comments and the sentences out: a comment or message
            // ending `only).` or `checkout(s).` splits to `.`, which would make every tracked
            // file an input of a step at the root.
            use super::comments::{sentence_periods, strip};
            let uncommented = sentence_periods(&strip(text)).into_owned();
            let prose: Vec<String> = (tokens.iter())
                .map(|token| sentence_periods(token).into_owned())
                .collect();
            let mut named: BTreeSet<&str> = tokens.iter().map(String::as_str).collect();
            named.extend(prose.iter().flat_map(|token| words(token)));
            named.extend(words(&uncommented));
            self.unread_directories(root, &named, dirs, here);
        }
        // A project folder given to a project script the step runs (`tools/check.sh tools`): the
        // script may read or run any file in it (#664).
        if script {
            self.folders_given(root, text, dirs);
        }
        let mut named = spoken;
        named.extend(words(text));
        // A file the script only reads (`cp .env.test .env.development`) isn't run, so what
        // its text names isn't searched for an environment file write (#775).
        let read = if script {
            super::super::env_files::only_read_paths(root, text, dirs.iter().map(String::as_str))
        } else {
            Default::default()
        };
        for word in named {
            for relative in dirs.iter().flat_map(|dir| resolve_each(dir, word)) {
                // A symbolic link out of the project (`tools/x.log -> /etc/apt/apt.conf.d/x`)
                // makes a project path name a file outside it, which a write may reach.
                if let Some(link) = super::super::links_out::link_out_of(root, &relative) {
                    self.unplaced.insert(format!(
                        "`{word}`, through `{link}`, a symbolic link out of the project"
                    ));
                    continue;
                }
                // A path through a link inside the project (`bin/run.sh`, `bin -> scripts`) is
                // the file it leads to (`scripts/run.sh`): named the same in a full checkout and
                // a sparse one, which may have left the link's target out of the disk.
                let relative = super::super::super::real_path(root, &relative).unwrap_or(relative);
                // A file inside a submodule counts by the submodule's pin, as git tracks it,
                // whether the submodule is checked out or not.
                if let Some(submodule) = self.submodule_holding(&relative) {
                    self.files.insert(submodule);
                    continue;
                }
                // An ignored file isn't one: CI's checkout never has it. One cigen can't read
                // (a sparse checkout left it out) makes the job run.
                if !read.contains(&relative) {
                    self.notes_env_file(script, root, &relative, dirs);
                }
                match crate::tree::is_file(root, Path::new(&relative)) {
                    Ok(true) => {
                        self.files.insert(relative);
                    }
                    Ok(false) => {}
                    Err(error) => {
                        self.unplaced.insert(format!("`{relative}`: {error}"));
                    }
                }
            }
        }
    }
}

impl Walk<'_> {
    /// Every file in each tracked project folder `text` gives a project script it runs, from
    /// each of `dirs` (#664). A word that isn't a folder is left to the file search.
    fn folders_given(&mut self, root: &Path, text: &str, dirs: &BTreeSet<String>) {
        for (script, words) in crate::inputs::paths::script_arguments(text) {
            let is_script = |dir: &String| {
                (resolve_each(dir, &script).into_iter())
                    .any(|path| crate::tree::is_file(root, Path::new(&path)).unwrap_or(false))
            };
            if !dirs.iter().any(is_script) {
                continue;
            }
            for word in &words {
                // `""` for the root (`.`, `./`, the workspace): every file.
                let each = |dir: &String| crate::inputs::paths::resolve_dir_each(dir, word);
                for relative in dirs.iter().flat_map(each) {
                    let folder = relative.is_empty()
                        || crate::tree::is_dir(root, Path::new(&relative)).unwrap_or(false);
                    if folder {
                        let why = super::super::step_patterns::FOLDER_GIVEN;
                        self.unread_directory(root, word, &relative, why);
                    }
                }
            }
        }
    }
}
