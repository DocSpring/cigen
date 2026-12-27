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
        &mut self,
        dir: &str,
        placed: &Placed,
    ) -> Option<String> {
        match placed {
            Placed::Climb(path) => crate::inputs::paths::climbs_out(dir, path, false),
            Placed::Fetched(path) => crate::inputs::paths::climbs_out(dir, path, true),
            // Only a `cd` or a working directory outside the project takes it out, which
            // `follow` and `script` check.
            Placed::Download(_) => None,
            Placed::Ran(path) | Placed::Script(path) => self.script_out(dir, path),
            Placed::JqProgram(path) => self.jq_program_out(dir, path),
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
        let mut out = None;
        'placed: for (_, placed) in &here {
            for place in ran.iter() {
                out = self.placed_out(&place.at, placed);
                if out.is_some() {
                    break 'placed;
                }
            }
        }
        if let Some(why) = &out {
            self.unplaced.insert(why.clone());
        }
        out.is_some()
    }

    /// Notes a download after `step`, a `cd` from `dir` out of the project (`cd .. && curl -o x
    /// URL`, `cd ~`, `cd /etc`), as outside it: the walk stops there, and setting the step aside
    /// would hide it (#738's review, #746). `climbs` holds only the entries of commands not yet
    /// reached.
    ///
    /// When that `cd` stays in a temporary directory (`cd /tmp`), each later one in `later` (the
    /// moves after it, from `index`) is checked as well: from there `cd ..` is `/`, and a
    /// download after it lands outside the project too (#757).
    pub(super) fn downloads_after_cd(
        &mut self,
        dir: &str,
        step: &Move,
        climbs: &[(usize, Placed)],
        later: &[Move],
        index: usize,
    ) {
        let (Move::Cd(target) | Move::Push(target)) = step else {
            return;
        };
        if self.rules.cd_leaves_project(dir, target) {
            self.downloads_outside(climbs, &format!("after a `cd` to {}", quoted(target)));
            return;
        }
        for (offset, step) in later.iter().enumerate() {
            match step {
                Move::Cd(next) | Move::Push(next) => {
                    if self.rules.cd_from_unknown_leaves(next) {
                        let at = index + 1 + offset;
                        let after: Vec<(usize, Placed)> = (climbs.iter())
                            .filter(|(command, _)| *command > at)
                            .cloned()
                            .collect();
                        let why = format!(
                            "after a `cd` to {}, then to {}",
                            quoted(target),
                            quoted(next)
                        );
                        self.downloads_outside(&after, &why);
                        return;
                    }
                }
                // `popd` or `cd -` goes back where cigen can't tell: most often the project.
                Move::Pop | Move::Back => return,
                _ => {}
            }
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
