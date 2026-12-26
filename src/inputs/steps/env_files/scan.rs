//! The search behind `env_files.rs` (#529): a file's text mentions `$GITHUB_PATH`,
//! `$GITHUB_ENV`, `$BASH_ENV` or a workflow command (`::add-path::`), or names a file that does,
//! or runs a task runner whose files do, or a script by a path cigen can't build. The set of
//! files seen bounds the walk, however deep.

use super::bytes::views;
use super::cache::{self, Facts};
use super::own_dirs::{makefile, own_dirs_replaced, shown, split_curdir, with_curdir};
use crate::inputs::paths::mentions_env_file;
use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::Arc;

/// What a file read through a task runner's files is held under in `seen` and the cache, apart
/// from the same file read strictly. No path starts with a NUL.
const RUNNER_KEY: &str = "\0runner:";

/// What a file another file only mentions is held under: searched by its own text, apart from
/// the same file run (#780, #793).
const MENTION_KEY: &str = "\0mention:";

/// What the file a step names is held under when its own writes read as the step's (#586):
/// searched for the files it leads to, apart from the same file searched whole.
const OWN_KEY: &str = "\0own:";

/// Extensions of scripts a shell or an interpreter runs.
const SCRIPTS: &[&str] = &[
    ".sh", ".bash", ".zsh", ".ksh", ".pl", ".py", ".rb", ".js", ".mjs", ".cjs", ".ts", ".mk",
    ".ps1",
];

/// Whether `text` writes an environment file or prints a workflow command that changes one. The
/// names are matched in any letter case: Windows looks variables up that way, so a script that
/// writes `os.environ["github_path"]` adds to the path there (#570).
pub(super) fn writes(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    mentions_env_file(&text.to_ascii_uppercase())
        || lower.contains("::add-path::")
        || lower.contains("::set-env ")
}

/// The cache's key for a search from `dirs`: their paths, and a line of its own when a name in
/// another letter case leads nowhere, since the files a text leads to differ then.
fn context(dirs: &BTreeSet<String>, case_sensitive: bool) -> String {
    let mut context = dirs.iter().cloned().collect::<Vec<_>>().join("\n");
    if case_sensitive {
        context.push_str("\n\0case-sensitive");
    }
    context
}

pub(super) struct Scan<'r> {
    pub root: &'r Path,
    seen: BTreeSet<String>,
    /// The directories the step runs in (its start, and each it moves to), where a script it
    /// runs finds its task runner's files and relative names.
    dirs: BTreeSet<String>,
    /// `dirs` joined, for the cache, with a mark when `case_sensitive`.
    context: String,
    /// The step's or the job's `env:` sets a variable that changes what make reads or runs
    /// (`make_goals::MAKE_VARIABLES`): every makefile is read for every target.
    make_env: bool,
    /// Every run of the job is on Linux: a name in another letter case leads nowhere
    /// (`case_matches`).
    case_sensitive: bool,
    /// Each part of the paths in the project (`cache::names`).
    names: Arc<Option<HashSet<String>>>,
    /// Every listed path by its lower case (`cache::lowered`), read the first time a name isn't
    /// a file as written.
    lowered: std::cell::OnceCell<Arc<std::collections::HashMap<String, Vec<String>>>>,
    /// The project's submodules: cigen doesn't read inside one, so a file there may write
    /// anything.
    submodules: Vec<String>,
    /// The directories the files read so far move into (`moves.rs`).
    moved: BTreeSet<String>,
    /// Files the step's own script only reads (#775): not followed from its text, though one a
    /// file it runs reaches still is.
    only_read: BTreeSet<String>,
    /// The file the step names that the next [`Scan::reached`] reads with its own writes as
    /// the step's (#586, `script_writes_read`): its mentions don't count, though what it leads
    /// to still does. A file reached through it is searched whole.
    own_next: Option<String>,
    /// Whether a file's writes were read as the step's.
    pub read_own: bool,
    /// How the last search that found a write got there: each file it went through, the last
    /// with why it counts (#658).
    trail: Vec<String>,
}

impl<'r> Scan<'r> {
    /// A search from a step that runs in `dirs` (the root when empty).
    pub fn new<'d>(root: &'r Path, dirs: impl IntoIterator<Item = &'d str>) -> Self {
        let mut dirs: BTreeSet<String> = dirs.into_iter().map(str::to_string).collect();
        dirs.insert(String::new());
        Self {
            root,
            seen: BTreeSet::new(),
            context: context(&dirs, false),
            make_env: false,
            dirs,
            case_sensitive: false,
            names: cache::names(root),
            lowered: std::cell::OnceCell::new(),
            submodules: crate::pathspec::submodule_pins(root)
                .map(|pins| {
                    pins.keys()
                        .map(|path| crate::pathspec::slash(path))
                        .collect()
                })
                .unwrap_or_default(),
            moved: BTreeSet::new(),
            only_read: BTreeSet::new(),
            own_next: None,
            read_own: false,
            trail: Vec::new(),
        }
    }

    /// The search, leaving out `files` where the step's own script names them (#775).
    pub fn only_reading(mut self, files: BTreeSet<String>) -> Self {
        self.only_read = files;
        self
    }

    /// The search for a job whose every run is on Linux (`case_sensitive`), or not.
    pub fn case_sensitive(mut self, case_sensitive: bool) -> Self {
        self.case_sensitive = case_sensitive;
        self.context = context(&self.dirs, case_sensitive);
        self
    }

    /// The search for a step whose `env:` (or its job's) sets a variable that changes what
    /// make reads or runs (`make_env`), or not.
    pub fn make_env(mut self, make_env: bool) -> Self {
        self.make_env = make_env;
        self
    }

    /// Whether the makefiles this search reads are read for every target.
    pub(super) fn every_make_target(&self) -> bool {
        self.make_env
    }

    /// Whether `path` is inside a submodule, as written or through a tracked link
    /// (`libs -> vendor/lib`, `libs/setup.sh`).
    pub(super) fn in_submodule(&self, path: &str) -> bool {
        let inside = |path: &str| {
            (self.submodules.iter()).any(|link| {
                (path.strip_prefix(link.as_str())).is_some_and(|rest| rest.starts_with('/'))
            })
        };
        !self.submodules.is_empty()
            && (inside(path)
                || crate::inputs::real_path(self.root, path).is_some_and(|real| inside(&real)))
    }

    /// Runs `search` until the files it reads move into no directory it doesn't resolve from
    /// yet: each one found joins the step's directories (and the cache's key), and the search
    /// starts again (`cd sub; sh ../tools/b.sh`, where `b.sh`'s `make` reads `sub/Makefile`).
    fn until_settled(&mut self, search: impl Fn(&mut Self) -> bool) -> bool {
        loop {
            if search(self) {
                return true;
            }
            let new: Vec<String> = self.moved.difference(&self.dirs).cloned().collect();
            if new.is_empty() {
                return false;
            }
            self.dirs.extend(new);
            self.context = context(&self.dirs, self.case_sensitive);
            self.seen.clear();
        }
    }

    /// The listed files whose path is `path` in another letter case (#570): none when every
    /// run is on Linux, where the name can only be the file it spells.
    pub(super) fn case_matches(&self, path: &str) -> Vec<String> {
        if self.case_sensitive {
            return Vec::new();
        }
        let lowered = self.lowered.get_or_init(|| cache::lowered(self.root));
        (lowered.get(&path.to_lowercase()).into_iter().flatten())
            .filter(|listed| listed.as_str() != path)
            .cloned()
            .collect()
    }

    /// Whether the project file `relative` writes an environment file (`writes`), isn't text,
    /// or reaches one that does.
    pub fn file(&mut self, relative: &str) -> bool {
        self.until_settled(|scan| scan.reached_named(relative, true, false))
    }

    /// Whether `relative` is a text file whose mentions of an environment file are each a line
    /// a step could write itself (#586).
    fn own_writes(&self, relative: &str) -> bool {
        !self.in_submodule(relative)
            && crate::tree::read_to_string(self.root, Path::new(relative))
                .ok()
                .flatten()
                .is_some_and(|text| {
                    writes(&text) && crate::inputs::paths::script_writes_read(&text)
                })
    }

    /// [`Scan::reached`] for a file the step itself names and runs or sources: one whose own
    /// writes a step could make counts by what it leads to (#586).
    fn reached_named(&mut self, relative: &str, named: bool, mentioned: bool) -> bool {
        if !mentioned && self.own_writes(relative) {
            self.own_next = Some(relative.to_string());
        }
        self.reached(relative, named, false, mentioned)
    }

    /// [`Scan::file`] for a file the step names (`named`) or one reached through another. A
    /// file that isn't UTF-8 counts as a write when named; one a script merely mentions (more
    /// often an image or a fixture, `spec/fixtures/files/a.png`) only when its bytes hold one
    /// of the names.
    ///
    /// A file read through a task runner's files (`through_runner`: a `Rakefile` and every
    /// `lib/tasks/*.rake`, a `package.json`, and what those name) writes one only by its text: a
    /// script there run by a computed path (`sh ${dir}x.sh`) is most often one task among many
    /// the step doesn't run, and taken as a write it made every `rake` step refused in a Rails
    /// project. Its answer is cached apart from a strict one.
    ///
    /// A file another file's text only `mentioned` (`scan/mentions.rs`: a Markdown file it
    /// doesn't run, a `package.json`'s data) is searched for the names itself, but what it
    /// names isn't followed: it isn't run, so what it names isn't either (#780, #793). Its answer
    /// is held apart from one the text runs.
    fn reached(
        &mut self,
        relative: &str,
        named: bool,
        through_runner: bool,
        mentioned: bool,
    ) -> bool {
        let own = self.own_next.take().as_deref() == Some(relative);
        let key = match (through_runner, mentioned) {
            _ if own => format!("{OWN_KEY}{relative}"),
            (_, true) => format!("{MENTION_KEY}{relative}"),
            (true, false) => format!("{RUNNER_KEY}{relative}"),
            (false, false) => relative.to_string(),
        };
        if !self.seen.insert(key.clone()) {
            return false;
        }
        let facts = self.facts(relative, own);
        self.moved.extend(facts.dirs.iter().cloned());
        let path = shown(relative).to_string();
        let mut leaf = |why: &str| {
            self.trail = vec![format!("`{path}`, which {why}")];
            true
        };
        if named && facts.not_utf8 {
            return leaf("isn't text");
        }
        if mentioned {
            return facts.writes && leaf("names one");
        }
        if let Some(found) = cache::known(self.root, &self.context, &key) {
            return found && leaf("leads to one");
        }
        self.read_own |= own;
        let found = (facts.unseen.is_some_and(&mut leaf))
            || (facts.writes
                && leaf(if facts.unread {
                    "cigen can't read"
                } else {
                    "names one"
                }))
            || (facts.computed
                && !through_runner
                && leaf("runs a script by a path cigen can't see"))
            || (facts.next.iter()).any(|file| {
                let mentioned = facts.mentioned.contains(file);
                self.reached(file, false, through_runner, mentioned)
            })
            || (facts.runner_next.iter()).any(|file| self.reached(file, false, true, false));
        if found {
            if self
                .trail
                .first()
                .is_none_or(|first| !first.starts_with(&format!("`{path}`")))
            {
                self.trail.insert(0, format!("`{path}`"));
            }
            cache::remember(self.root, &self.context, [&key], true);
        }
        found
    }

    /// What `relative` says itself (read once per snapshot and set of step directories): each
    /// way its bytes read as text (`views`) searched and its names gathered. With `own`, its
    /// mentions of an environment file are the step's own writes (#586): its names are
    /// gathered all the same, under a key of their own.
    fn facts(&self, file: &str, own: bool) -> Arc<Facts> {
        // A makefile read for the targets a `make` runs (`make_goals.rs`).
        let (relative, goals) = super::make_goals::split(file);
        // A `package.json` read for the scripts a command runs (`npm.rs`, #816).
        let (relative, selected) = super::npm::split(relative);
        // A makefile read by a `make` that runs in a known directory (`runners.rs`).
        let (relative, curdir) = split_curdir(relative);
        let key = match own {
            true => format!("{OWN_KEY}{file}"),
            false => file.to_string(),
        };
        cache::facts(self.root, &self.context, &key, || {
            if self.in_submodule(relative) {
                return Facts {
                    writes: true,
                    unread: true,
                    ..Facts::default()
                };
            }
            let bytes = match crate::tree::read(self.root, Path::new(relative)) {
                Ok(Some(bytes)) => bytes,
                Ok(None) => return Facts::default(),
                Err(_) => {
                    return Facts {
                        writes: true,
                        unread: true,
                        ..Facts::default()
                    };
                }
            };
            let dir = relative.rsplit_once('/').map_or("", |(dir, _)| dir);
            let not_utf8 = std::str::from_utf8(&bytes).is_err();
            // A binary file: its computed option values are more often bytes that look like one
            // (`-C…$` in a compressed file, #556 round 7). A text file with a NUL (in a comment)
            // or in Latin-1 isn't one.
            let binary = not_utf8 && bytes.contains(&0);
            let npm = relative == "package.json" || relative.ends_with("/package.json");
            let workspace =
                relative == "pnpm-workspace.yaml" || relative.ends_with("/pnpm-workspace.yaml");
            let mut views = views(&bytes);
            if npm && let Some(selected) = &selected {
                for view in &mut views {
                    if let Some(narrowed) = super::npm::narrowed(view, selected) {
                        *view = narrowed;
                    }
                }
            }
            if let Some(goals) = &goals {
                for view in &mut views {
                    // A form this can't narrow: the whole file is read.
                    if let Some(narrowed) = super::make_narrow::narrowed(view, goals) {
                        *view = narrowed;
                    }
                }
            }
            let refused = Facts {
                not_utf8,
                writes: true,
                ..Facts::default()
            };
            if !own && views.iter().any(|text| writes(text)) {
                return refused;
            }
            let (mut next, mut mentioned, mut runner_next, mut dirs) = (
                BTreeSet::new(),
                BTreeSet::new(),
                BTreeSet::new(),
                BTreeSet::new(),
            );
            let mut followed = BTreeSet::new();
            let mut computed = false;
            let mut unseen = None;
            for text in &views {
                // Each reading is put in its own directory's terms once, for both searches.
                let text = &own_dirs_replaced(dir, text, Some(relative), curdir);
                unseen = unseen.or_else(|| self::unseen::reach(Some(relative), text));
                let code = mentions::code(relative, text);
                // A script by a computed path, or a move to a computed directory: where it leads
                // isn't known. What the text names literally is followed all the same.
                let (files, runs, runners, computed_link) =
                    self.links(dir, text, true, code, Some(relative));
                // A data file it names but doesn't run is mentioned (#780, `scan/data.rs`).
                (followed).extend(
                    files
                        .iter()
                        .filter(|file| !self.data(file) || runs.contains(file))
                        .cloned(),
                );
                // A `package.json`'s or a `pnpm-workspace.yaml`'s data: what only its data keys
                // name is mentioned (#793).
                let split = match () {
                    _ if npm => mentions::npm_data(text),
                    _ if workspace => mentions::workspace_data(text),
                    _ => None,
                };
                if let Some((data, rest)) = split {
                    let (in_rest, ..) = self.links(dir, &rest, true, false, Some(relative));
                    let (in_data, ..) = self.links(dir, &data, true, false, Some(relative));
                    followed.retain(|file| !in_data.contains(file) || in_rest.contains(file));
                }
                next.extend(files);
                runner_next.extend(runners);
                let (moved, computed_move) = self.moves(dir, text, npm, binary);
                dirs.extend(moved);
                computed |= computed_link
                    || computed_move
                    || self::computed_runs::runs_variable(relative, text);
            }
            mentioned.extend(next.difference(&followed).cloned());
            // A makefile this one includes is read by the same `make`, in the same directory.
            let carried = |file: String| match curdir {
                Some(curdir) if makefile(&file) => with_curdir(&file, curdir),
                _ => file,
            };
            let next: BTreeSet<String> = next.into_iter().map(carried).collect();
            let mentioned: BTreeSet<String> = mentioned.into_iter().map(carried).collect();
            Facts {
                not_utf8,
                writes: false,
                unread: false,
                computed,
                unseen,
                next: next.into_iter().collect(),
                mentioned: mentioned.into_iter().collect(),
                runner_next: runner_next.into_iter().collect(),
                dirs: dirs.into_iter().collect(),
            }
        })
    }

    /// How the last search that found a write got there, as an error names it: `a.sh` → `b.sh`,
    /// which names one (#658).
    pub fn trail(&self) -> Option<String> {
        (!self.trail.is_empty()).then(|| self.trail.join(" → "))
    }

    /// Records, when a search from here found no write, that none of the files it went
    /// through reaches one, and returns `found`.
    pub fn finish(&self, found: bool) -> bool {
        if !found {
            cache::remember(self.root, &self.context, &self.seen, false);
        }
        found
    }

    /// Whether `text`, run from `dir`, names a file that writes one, runs a task runner whose
    /// files do, or (when `nested`, a file cigen doesn't read with the shell grammar) runs a
    /// script by a path built from a value cigen can't see (`. "$D/setup.sh"`).
    pub fn text(&mut self, dir: &str, text: &str, nested: bool) -> bool {
        let text = &own_dirs_replaced(dir, text, None, None);
        if let Some(why) = unseen::reach(None, text) {
            self.trail = vec![format!("a command that {why}")];
            return true;
        }
        let (moves, computed) = self.moves(dir, text, false, false);
        if computed {
            self.trail = vec!["a move to a directory cigen can't see".to_string()];
            return true;
        }
        self.moved.extend(moves);
        self.until_settled(|scan| {
            let (mut next, run, runners, computed) = scan.links(dir, text, nested, false, None);
            if !nested {
                next.retain(|file| !scan.only_read.contains(file));
            }
            (computed && {
                scan.trail = vec!["a script by a path cigen can't see".to_string()];
                true
            }) || (next.iter()).any(|file| {
                let mentioned = scan.data(file) && !run.contains(file);
                match nested {
                    false => scan.reached_named(file, false, mentioned),
                    true => scan.reached(file, false, false, mentioned),
                }
            }) || (runners.iter()).any(|file| scan.reached(file, false, true, false))
        })
    }
}

mod computed_runs;
mod data;
mod make_shell;
mod mentions;
mod reach;
mod unseen;
