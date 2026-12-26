//! The scripts a step sources first, by a literal path: one that only exports literals is taken
//! out (#904), and any other is read where `source` stands, its committed text judged by the
//! strict reader as the step's own (#604). Each is then an input.

use super::super::{Starts, Walk, step_patterns, trusted};
use super::comments::{sentence_periods, strip};
use std::collections::BTreeSet;
use std::path::Path;

/// What the steps before this one left that may have changed a project file where cigen can't
/// tell what. It's taken before the step's own text is read, whose commands set the same flags.
struct Earlier {
    /// A write cigen can't name, an action's or a module's step, an environment file or an
    /// extracted artifact.
    unseen: bool,
    /// The names of the files they wrote.
    names: Vec<String>,
}

impl Walk<'_> {
    /// `text` with each line that sources a script taken out, when it only exports literals
    /// ([`Walk::literal_file`]), or replaced by the script's text ([`Walk::inlined`]), when each
    /// is on a line of its own, from where the step starts: each script is then an input. None
    /// for any other text, which is read as it stands.
    pub(in crate::inputs::steps) fn without_sourced(
        &mut self,
        text: &str,
        starts: &Starts,
    ) -> Option<String> {
        let root = self.root?;
        // A comment's or a sentence's `.` sources nothing.
        let read = sentence_periods(&strip(text)).into_owned();
        if starts.outside.is_some() || !trusted::sources(&read) {
            return None;
        }
        let mut dirs = starts.dirs.clone();
        dirs.insert(starts.start.clone());
        let earlier = self.earlier_writes();
        let paths = trusted::sourced_paths(&read)?;
        let files = self.sourced_files(root, &paths, &dirs, &earlier)?;
        // The index in `paths` of the script a line sources.
        let source_line = |line: &str| {
            let words: Vec<&str> = line.split_whitespace().collect();
            let [word, path] = words.as_slice() else {
                return None;
            };
            if !matches!(*word, "source" | ".") {
                return None;
            }
            paths.iter().position(|sourced| {
                [
                    sourced.clone(),
                    format!("\"{sourced}\""),
                    format!("'{sourced}'"),
                ]
                .contains(&path.to_string())
            })
        };
        // Comments come out up to each line's end, so the lines match.
        let lines: Vec<&str> = text.split('\n').collect();
        let read_lines: Vec<&str> = read.split('\n').collect();
        if lines.len() != read_lines.len() {
            return None;
        }
        let mut taken = 0;
        let rest: Vec<&str> = (lines.iter().zip(&read_lines))
            .map(|(line, read)| match source_line(read) {
                Some(index) => {
                    taken += 1;
                    files[index].1.as_deref().unwrap_or("")
                }
                None => line,
            })
            .collect();
        if taken != paths.len() {
            return None;
        }
        let rest = rest.join("\n");
        for file in files.into_iter().flat_map(|(files, _)| files) {
            self.add_pattern(file, step_patterns::SOURCED);
        }
        Some(rest)
    }

    /// [`Earlier`], as the steps read so far leave it.
    fn earlier_writes(&self) -> Earlier {
        let carried = self.outside_written.borrow();
        Earlier {
            unseen: carried.unnamed
                || carried.opaque
                || carried.env_file
                || !carried.artifacts.is_empty(),
            names: carried.names.clone(),
        }
    }

    /// The project files each of `paths` names, run from each of `here`, with the text that stands
    /// for its `source` line: none for one that only exports literals ([`Walk::literal_file`]),
    /// or its own ([`Walk::inlined`]). None when any is neither, or when an earlier step may have
    /// changed it: the step is read as it stands. The step sources them before it runs anything
    /// else ([`trusted::sourced_paths`]).
    fn sourced_files(
        &self,
        root: &Path,
        paths: &[String],
        here: &BTreeSet<String>,
        earlier: &Earlier,
    ) -> Option<Vec<(Vec<String>, Option<String>)>> {
        // A file an earlier step may have written holds what cigen never saw.
        if earlier.unseen {
            return None;
        }
        let mut files = Vec::new();
        for path in paths {
            let name = path.rsplit('/').next().unwrap_or(path);
            if earlier.names.iter().any(|written| written == name) {
                return None;
            }
            let all: Vec<String> = here.iter().map(|dir| joined(dir, path)).collect();
            if all.iter().all(|file| self.literal_file(root, file)) {
                files.push((all, None));
                continue;
            }
            // Read in place only from one directory, where the path names one file, and only in
            // a step the strict reader judges: a trusted or set-aside step's text is read less
            // closely than hashing every file, which it does for any other script.
            let [file] = all.as_slice() else {
                return None;
            };
            if self.lenient() {
                return None;
            }
            let text = self.inlined(root, file)?;
            files.push((vec![file.clone()], Some(text)));
        }
        Some(files)
    }

    /// The text of `file` to read where a step sources it (#604): a plain file the commit holds,
    /// not a link, that sources nothing more, runs no `eval` and never `return`s, which would
    /// stop it partway where the step's own text would go on, and ends at the top level
    /// ([`crate::inputs::paths::complete`]): text that ran on into the step's next lines
    /// would be read as a program bash, which ends a sourced file there, doesn't run.
    fn inlined(&self, root: &Path, file: &str) -> Option<String> {
        let rel = Path::new(file);
        let held = matches!(
            crate::tree::entry(root, rel),
            Ok(crate::tree::Entry::File {
                skip_worktree: false
            } | crate::tree::Entry::Untracked)
        );
        if !held || !matches!(crate::tree::is_link(root, rel), Ok(false)) {
            return None;
        }
        let text = crate::tree::read_to_string(root, rel).ok()??;
        let read = sentence_periods(&strip(&text)).into_owned();
        let returns = read
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|word| word == "return");
        let whole = crate::inputs::paths::complete(&text);
        (whole && !returns && !trusted::sources(&read) && !text.contains('\r'))
            .then(|| text.trim_end().to_string())
    }

    /// Whether `file` is a plain file the commit holds, not a link, whose text only exports
    /// literals that name no project file.
    fn literal_file(&self, root: &Path, file: &str) -> bool {
        let rel = Path::new(file);
        let held = matches!(
            crate::tree::entry(root, rel),
            Ok(crate::tree::Entry::File {
                skip_worktree: false
            } | crate::tree::Entry::Untracked)
        );
        if !held || !matches!(crate::tree::is_link(root, rel), Ok(false)) {
            return false;
        }
        let Ok(Some(text)) = crate::tree::read_to_string(root, rel) else {
            return false;
        };
        // A value naming a project file or directory anywhere may be one a program reads. A
        // listing cigen can't read names one.
        let names_a_file = |piece: &str| {
            crate::tree::files_matching(root, |path| path.split('/').any(|part| part == piece))
                .map_or(true, |found| found.is_none_or(|found| !found.is_empty()))
        };
        trusted::accepted(&text, &names_a_file)
    }
}

/// `path` from the project directory `dir` (`""` for the root), without `./` parts.
fn joined(dir: &str, path: &str) -> String {
    (dir.split('/').chain(path.split('/')))
        .filter(|part| !part.is_empty() && *part != ".")
        .collect::<Vec<_>>()
        .join("/")
}
