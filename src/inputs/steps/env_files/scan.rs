//! The search behind `env_files.rs` (#529): a file's text mentions `$GITHUB_PATH`,
//! `$GITHUB_ENV`, `$BASH_ENV` or a workflow command (`::add-path::`), or names a file that does,
//! or runs a task runner whose files do, or a script by a path cigen can't build. The set of
//! files seen bounds the walk, however deep.

use super::bytes::views;
use super::cache::{self, Facts};
use super::own_dirs::own_dirs_replaced;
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

/// Whether `relative` is a Markdown file, by its extension alone (#780).
pub(super) fn markdown(relative: &str) -> bool {
    let name = relative.rsplit('/').next().unwrap_or(relative);
    name.rsplit_once('.').is_some_and(|(_, ext)| {
        ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown")
    })
}

/// Extensions of scripts a shell or an interpreter runs.
const SCRIPTS: &[&str] = &[
    ".sh", ".bash", ".zsh", ".ksh", ".pl", ".py", ".rb", ".js", ".mjs", ".cjs", ".ts", ".mk",
    ".ps1",
];

/// Whether `text` writes an environment file or prints a workflow command that changes one.
pub(super) fn writes(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    mentions_env_file(text) || lower.contains("::add-path::") || lower.contains("::set-env ")
}

/// What a search looks for in each file it reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::inputs::steps) enum Target {
    /// A write of an environment file ([`writes`]).
    EnvWrites,
    /// A container tool named as a word ([`names_containers`], #806): after a pull of an image
    /// cigen can't see, a file that may run one may run that image.
    Containers,
}

/// The words that name a tool that runs or builds images.
const CONTAINER_WORDS: &[&str] = &["docker", "podman", "nerdctl", "compose", "buildx"];

/// Whether `text` holds one of [`CONTAINER_WORDS`] as a word: between characters that aren't
/// letters, digits or `_` (`docker-compose` holds two).
pub(in crate::inputs::steps) fn names_containers(text: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|word| {
            CONTAINER_WORDS
                .iter()
                .any(|tool| word.eq_ignore_ascii_case(tool))
        })
}

impl Target {
    fn matches(self, text: &str) -> bool {
        match self {
            Target::EnvWrites => writes(text),
            Target::Containers => names_containers(text),
        }
    }
}

pub(super) struct Scan<'r> {
    pub root: &'r Path,
    seen: BTreeSet<String>,
    /// The directories the step runs in (its start, and each it moves to), where a script it
    /// runs finds its task runner's files and relative names.
    dirs: BTreeSet<String>,
    /// `dirs` joined, for the cache.
    context: String,
    /// Each part of the paths in the project (`cache::names`).
    names: Arc<Option<HashSet<String>>>,
    /// The project's submodules: cigen doesn't read inside one, so a file there may write
    /// anything.
    submodules: Vec<String>,
    /// The directories the files read so far move into (`moves.rs`).
    moved: BTreeSet<String>,
    /// Files the step's own script only reads (#775): not followed from its text, though one a
    /// file it runs reaches still is.
    only_read: BTreeSet<String>,
    /// What the search looks for.
    target: Target,
}

impl<'r> Scan<'r> {
    /// A search from a step that runs in `dirs` (the root when empty).
    pub fn new<'d>(root: &'r Path, dirs: impl IntoIterator<Item = &'d str>) -> Self {
        let mut dirs: BTreeSet<String> = dirs.into_iter().map(str::to_string).collect();
        dirs.insert(String::new());
        Self {
            root,
            seen: BTreeSet::new(),
            context: dirs.iter().cloned().collect::<Vec<_>>().join("\n"),
            dirs,
            names: cache::names(root),
            submodules: crate::pathspec::submodule_pins(root)
                .map(|pins| {
                    pins.keys()
                        .map(|path| crate::pathspec::slash(path))
                        .collect()
                })
                .unwrap_or_default(),
            moved: BTreeSet::new(),
            only_read: BTreeSet::new(),
            target: Target::EnvWrites,
        }
    }

    /// The search, looking for `target` in place of an environment file's write. Its answers
    /// are cached apart.
    pub fn looking_for(mut self, target: Target) -> Self {
        self.target = target;
        self.context = format!("{target:?}\n{}", self.context);
        self
    }

    /// The search, leaving out `files` where the step's own script names them (#775).
    pub fn only_reading(mut self, files: BTreeSet<String>) -> Self {
        self.only_read = files;
        self
    }

    /// Whether `path` is inside a submodule, as written or through a tracked link
    /// (`libs -> vendor/lib`, `libs/setup.sh`).
    fn in_submodule(&self, path: &str) -> bool {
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
            let dirs = self.dirs.iter().cloned().collect::<Vec<_>>().join("\n");
            self.context = match self.target {
                Target::EnvWrites => dirs,
                target => format!("{target:?}\n{dirs}"),
            };
            self.seen.clear();
        }
    }

    /// Whether the project file `relative` writes an environment file (`writes`), isn't text,
    /// or reaches one that does.
    pub fn file(&mut self, relative: &str) -> bool {
        self.until_settled(|scan| scan.reached(relative, true, false, false))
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
        let key = match (through_runner, mentioned) {
            (_, true) => format!("{MENTION_KEY}{relative}"),
            (true, false) => format!("{RUNNER_KEY}{relative}"),
            (false, false) => relative.to_string(),
        };
        if !self.seen.insert(key.clone()) {
            return false;
        }
        let facts = self.facts(relative);
        self.moved.extend(facts.dirs.iter().cloned());
        if named && facts.not_utf8 {
            return true;
        }
        if mentioned {
            return facts.writes;
        }
        if let Some(found) = cache::known(self.root, &self.context, &key) {
            return found;
        }
        let found = facts.writes
            || (facts.computed && !through_runner)
            || (facts.next.iter()).any(|file| {
                let mentioned = facts.mentioned.contains(file);
                self.reached(file, false, through_runner, mentioned)
            })
            || (facts.runner_next.iter()).any(|file| self.reached(file, false, true, false));
        if found {
            cache::remember(self.root, &self.context, [&key], true);
        }
        found
    }

    /// What `relative` says itself (read once per snapshot and set of step directories): each
    /// way its bytes read as text (`views`) searched and its names gathered.
    fn facts(&self, file: &str) -> Arc<Facts> {
        // A `package.json` read for the scripts a command runs (`npm.rs`, #816).
        let (relative, selected) = super::npm::split(file);
        cache::facts(self.root, &self.context, file, || {
            if self.in_submodule(relative) {
                return Facts {
                    writes: true,
                    ..Facts::default()
                };
            }
            let bytes = match crate::tree::read(self.root, Path::new(relative)) {
                Ok(Some(bytes)) => bytes,
                Ok(None) => return Facts::default(),
                Err(_) => {
                    return Facts {
                        writes: true,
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
            let mut views = views(&bytes);
            if npm && let Some(selected) = &selected {
                for view in &mut views {
                    if let Some(narrowed) = super::npm::narrowed(view, selected) {
                        *view = narrowed;
                    }
                }
            }
            let refused = Facts {
                not_utf8,
                writes: true,
                ..Facts::default()
            };
            if views.iter().any(|text| self.target.matches(text)) {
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
            for text in &views {
                // Each reading is put in its own directory's terms once, for both searches.
                let text = &own_dirs_replaced(dir, text);
                let code = mentions::code(relative, text);
                // A script by a computed path, or a move to a computed directory: where it leads
                // isn't known. What the text names literally is followed all the same.
                let (files, runs, runners, computed_link) =
                    self.links(dir, text, true, code, Some(relative));
                // A Markdown file it names but doesn't run is mentioned (#780).
                (followed).extend(
                    files
                        .iter()
                        .filter(|file| !markdown(file) || runs.contains(file))
                        .cloned(),
                );
                // A `package.json`'s data: what only its data keys name is mentioned (#793).
                if npm && let Some((data, rest)) = mentions::npm_data(text) {
                    let (in_rest, ..) = self.links(dir, &rest, true, false, Some(relative));
                    let (in_data, ..) = self.links(dir, &data, true, false, Some(relative));
                    followed.retain(|file| !in_data.contains(file) || in_rest.contains(file));
                }
                next.extend(files);
                runner_next.extend(runners);
                let (moved, computed_move) = self.moves(dir, text, npm, binary);
                dirs.extend(moved);
                computed |= computed_link || computed_move;
            }
            mentioned.extend(next.difference(&followed).cloned());
            Facts {
                not_utf8,
                writes: false,
                computed,
                next: next.into_iter().collect(),
                mentioned: mentioned.into_iter().collect(),
                runner_next: runner_next.into_iter().collect(),
                dirs: dirs.into_iter().collect(),
            }
        })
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
        let text = &own_dirs_replaced(dir, text);
        let (moves, computed) = self.moves(dir, text, false, false);
        if computed {
            return true;
        }
        self.moved.extend(moves);
        self.until_settled(|scan| {
            let (mut next, run, runners, computed) = scan.links(dir, text, nested, false, None);
            if !nested {
                next.retain(|file| !scan.only_read.contains(file));
            }
            computed
                || (next.iter()).any(|file| {
                    let mentioned = markdown(file) && !run.contains(file);
                    scan.reached(file, false, false, mentioned)
                })
                || (runners.iter()).any(|file| scan.reached(file, false, true, false))
        })
    }
}

mod mentions;
mod reach;
