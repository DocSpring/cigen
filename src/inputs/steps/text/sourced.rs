//! The scripts a trusted or set-aside step sources, when cigen can read each in full (#904):
//! the step then hashes them in place of every file (#903).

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
    /// `text` with the lines that source a script taken out, when each sources one cigen reads
    /// ([`Walk::sourced_literals`]) on a line of its own, from where the step starts: each
    /// script is then an input. None for any other text, which is read as it stands.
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
        let files = self.sourced_literals(root, &read, &dirs, &earlier)?;
        let paths = trusted::sourced_paths(&read)?;
        let source_line = |line: &str| {
            let words: Vec<&str> = line.split_whitespace().collect();
            matches!(words.as_slice(), [word, path] if matches!(*word, "source" | ".")
            && paths.iter().any(|sourced| {
                [sourced.clone(), format!("\"{sourced}\""), format!("'{sourced}'")].contains(&path.to_string())
            }))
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
                true => {
                    taken += 1;
                    ""
                }
                false => line,
            })
            .collect();
        if taken != paths.len() {
            return None;
        }
        for file in files {
            self.add_pattern(file, step_patterns::SOURCED);
        }
        Some(rest.join("\n"))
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

    /// The project files the step's `text`, run from each of `here`, sources, when every one is
    /// a file the commit holds that only exports literals ([`trusted::accepted`]) and
    /// no earlier step may have changed. None when any isn't: the step then hashes every file.
    /// The step sources them before it runs anything else ([`trusted::sourced_paths`]).
    fn sourced_literals(
        &self,
        root: &Path,
        text: &str,
        here: &BTreeSet<String>,
        earlier: &Earlier,
    ) -> Option<Vec<String>> {
        let paths = trusted::sourced_paths(text)?;
        // A file an earlier step may have written holds what cigen never saw.
        if earlier.unseen {
            return None;
        }
        let mut files = Vec::new();
        for path in &paths {
            let name = path.rsplit('/').next().unwrap_or(path);
            if earlier.names.iter().any(|written| written == name) {
                return None;
            }
            for dir in here {
                let file = joined(dir, path);
                if !self.literal_file(root, &file) {
                    return None;
                }
                files.push(file);
            }
        }
        Some(files)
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
