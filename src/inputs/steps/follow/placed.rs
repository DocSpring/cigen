//! What a script's write targets and downloads leave behind, from where its commands run.

use super::super::Walk;
use super::super::shells::quoted;
use super::Places;
use crate::inputs::paths::{Move, Placed};

impl Walk<'_> {
    /// Why `placed`, from a command run in `dir`, makes the job always run: a write target that
    /// climbs out of the project, or text from a file that isn't one the job's hash reads (one
    /// git ignores or doesn't have, which an earlier step may have put there).
    pub(in crate::inputs::steps) fn placed_out(
        &self,
        dir: &str,
        placed: &Placed,
    ) -> Option<String> {
        match placed {
            Placed::Climb(path) => crate::inputs::paths::climbs_out(dir, path, false),
            Placed::Fetched(path) => crate::inputs::paths::climbs_out(dir, path, true),
            // Only a `cd` or a working directory outside the project takes it out, which
            // `follow` and `script` check.
            Placed::Download(_) => None,
            Placed::Ran(path) => {
                let outside = crate::inputs::paths::resolve(dir, path).is_none();
                outside.then(|| format!("`{path}`, a script the step runs, is outside the project"))
            }
            Placed::Script(path) => {
                // A walk without the checkout can't tell; the one with it decides.
                let root = self.root?;
                let outside =
                    path.starts_with('~') || crate::inputs::paths::resolve(dir, path).is_none();
                let ignored = !outside
                    && crate::inputs::paths::resolve(dir, path)
                        .is_some_and(|relative| ignored(root, &relative));
                (outside || ignored).then(|| {
                    format!(
                        "`{path}`, a script the step runs, isn't a file the job's hash reads: it's \
                         {}",
                        match outside {
                            true => "outside the project",
                            false => "one git ignores, which CI's checkout doesn't have",
                        }
                    )
                })
            }
            Placed::Text(path) => {
                // A walk without the checkout (the config's own, `unplaced`) can't tell which
                // files the hash reads; the one with it decides.
                let root = self.root?;
                let relative = crate::inputs::paths::resolve(dir, path);
                let hashed = relative.as_ref().is_some_and(|relative| {
                    crate::tree::is_file(root, std::path::Path::new(relative)).unwrap_or(false)
                });
                (!hashed).then(|| {
                    format!(
                        "`{}`, whose text goes into a system file, isn't a file the job's hash reads",
                        relative.as_deref().unwrap_or(path)
                    )
                })
            }
        }
    }

    /// Notes the job as unplaced when a write target of the command at `index` climbs out of
    /// the project from a place it runs in (`Carried::climbs`, #551), or a file it writes into a
    /// system file as seen text isn't one the job's hash reads there (#602), and takes that
    /// command's entries out of `climbs`.
    pub(super) fn climbs_out(
        &mut self,
        climbs: &mut Vec<(usize, Placed)>,
        index: usize,
        ran: &Places,
    ) -> bool {
        let (here, rest): (Vec<_>, Vec<_>) = std::mem::take(climbs)
            .into_iter()
            .partition(|(at, _)| *at == index);
        *climbs = rest;
        let out = (here.iter()).find_map(|(_, placed)| {
            ran.iter()
                .find_map(|place| self.placed_out(&place.at, placed))
        });
        if let Some(why) = &out {
            self.unplaced.insert(why.clone());
        }
        out.is_some()
    }

    /// Notes a download after `step`, a `cd` from `dir` out of the project (`cd .. && curl -o x
    /// URL`, `cd ~`, `cd /etc`), as outside it: the walk stops there, and setting the step aside
    /// would hide it (#738's review, #746). `climbs` holds only the entries of commands not yet
    /// reached.
    pub(super) fn downloads_after_cd(
        &mut self,
        dir: &str,
        step: &Move,
        climbs: &[(usize, Placed)],
    ) {
        let (Move::Cd(target) | Move::Push(target)) = step else {
            return;
        };
        if self.rules.leaves_project(dir, target) {
            self.downloads_outside(climbs, &format!("after a `cd` to {}", quoted(target)));
        }
    }

    /// Notes the first download in `climbs`, which lands outside the project (`after` says why),
    /// as a reason the job always runs.
    pub(in crate::inputs::steps) fn downloads_outside(
        &mut self,
        climbs: &[(usize, Placed)],
        after: &str,
    ) {
        let first = (climbs.iter()).find_map(|(_, placed)| match placed {
            Placed::Download(path) => Some(path),
            _ => None,
        });
        if let Some(path) = first {
            let why = crate::inputs::paths::download_outside(path, after);
            self.unplaced.insert(why);
        }
    }
}

/// Whether `relative` is a script the disk at `root` has but CI's checkout doesn't: one git
/// ignores (#622). The listings the walk already holds answer, so
/// this starts no git. A missing script fails in CI rather than skipping, and a path through a
/// tracked link or a submodule is left to the walk, which follows it and hashes what it leads to.
fn ignored(root: &std::path::Path, relative: &str) -> bool {
    let path = std::path::Path::new(relative);
    // tree: a script the step runs, on this machine's disk
    if !root.join(path).is_file() {
        return false;
    }
    // An error is taken as no file the checkout has: the job runs.
    if crate::tree::is_file(root, path).unwrap_or(false) {
        return false;
    }
    let through_link = (path.ancestors().skip(1))
        .filter(|parent| !parent.as_os_str().is_empty())
        .any(|parent| {
            matches!(
                crate::tree::entry(root, parent),
                Ok(crate::tree::Entry::File { .. })
            )
        });
    !through_link
}
