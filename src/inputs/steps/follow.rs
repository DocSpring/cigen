//! The first pass over a script: following its moves in order, as the shell would.

use super::Walk;
use super::shells::quoted;
use crate::inputs::paths::{Move, Place, Placed};
use std::collections::BTreeSet;

mod list;

use list::List;

/// More places than this a script may be in, and cigen stops following it: the job always runs.
const MAX_PLACES: usize = 16;

/// Where a script may be: its directory, `OLDPWD` and the `pushd` stack.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Where {
    at: String,
    previous: Option<String>,
    stack: Vec<String>,
}

type Places = BTreeSet<Where>;

/// An `if` or a subshell the script is in.
enum Frame {
    If {
        /// Where each finished branch's last command succeeded, and where it failed
        exits: (Places, Places),
        /// Where the next `elif` or `else` starts: where the condition failed
        otherwise: Places,
        /// The places the `if` was skipped at, by how they last went
        skipped: (Places, Places),
    },
    Subshell {
        ran: Places,
        skipped: (Places, Places),
        errexit: bool,
    },
}

impl Walk<'_> {
    /// Why `placed`, from a command run in `dir`, makes the job always run: a write target that
    /// climbs out of the project, or text from a file that isn't one the job's hash reads (one
    /// git ignores or doesn't have, which an earlier step may have put there).
    pub(super) fn placed_out(&self, dir: &str, placed: &Placed) -> Option<String> {
        match placed {
            Placed::Climb(path) => crate::inputs::paths::climbs_out(dir, path, false),
            Placed::Fetched(path) => crate::inputs::paths::climbs_out(dir, path, true),
            // Only a `cd` above the root takes it out, which `follow` checks.
            Placed::Download(_) => None,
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
    fn climbs_out(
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

    /// Notes a download after `step`, a `cd` from `dir` above the project's root
    /// (`cd .. && curl -o x URL`), as outside it: the walk stops there, and setting the step aside
    /// would hide it (#738's review). `climbs` holds only the entries of commands not yet reached.
    fn downloads_above(&mut self, dir: &str, step: &Move, climbs: &[(usize, Placed)]) {
        let (Move::Cd(target) | Move::Push(target)) = step else {
            return;
        };
        if !self.rules.leaves_root(dir, target) {
            return;
        }
        let later = (climbs.iter()).find_map(|(_, placed)| match placed {
            Placed::Download(path) => Some(path),
            _ => None,
        });
        if let Some(path) = later {
            self.unplaced
                .insert(crate::inputs::paths::download_above(path, &quoted(target)));
        }
    }

    /// Follows `moves` in order from `start`, as the shell would, and returns every directory
    /// the script may reach: each `&&` and `||` runs its command only where the one before it
    /// succeeded or failed, each `if` branch starts where its condition went, and with
    /// `errexit` a failing command stops the script. At the first move it can't follow, or past
    /// [`MAX_PLACES`], it notes the job as unplaced and stops: where the script goes after that
    /// is unknown.
    pub(super) fn follow(
        &mut self,
        moves: &[Move],
        start: &str,
        mut errexit: bool,
        climbs: &mut Vec<(usize, Placed)>,
    ) -> BTreeSet<String> {
        let mut reached = BTreeSet::new();
        let mut list = List::starting(BTreeSet::from([Where {
            at: start.to_string(),
            previous: None,
            stack: Vec::new(),
        }]));
        let mut frames: Vec<Frame> = Vec::new();
        for (index, step) in moves.iter().enumerate() {
            match step {
                Move::Cd(_) | Move::Push(_) | Move::Pop | Move::Back => {
                    let (ran, skipped_succeeded, skipped_failed) = list.next_command();
                    let mut moved = Places::new();
                    for place in &ran {
                        match self.moved(place, step) {
                            Some(next) => moved.insert(next),
                            None => {
                                self.downloads_above(&place.at, step, climbs);
                                return reached;
                            }
                        };
                    }
                    list.ran((skipped_succeeded, skipped_failed), moved, ran);
                }
                Move::Command | Move::Errexit(_) => {
                    let (ran, skipped_succeeded, skipped_failed) = list.next_command();
                    if self.climbs_out(climbs, index, &ran) {
                        return reached;
                    }
                    let failed = if matches!(step, Move::Errexit(_)) {
                        Places::new()
                    } else {
                        ran.clone()
                    };
                    list.ran((skipped_succeeded, skipped_failed), ran, failed);
                    if let Move::Errexit(on) = step {
                        errexit = *on;
                    }
                }
                Move::Exit => {
                    let (_, skipped_succeeded, skipped_failed) = list.next_command();
                    list.ran(
                        (skipped_succeeded, skipped_failed),
                        Places::new(),
                        Places::new(),
                    );
                }
                Move::And | Move::Or => list.operator = Some(step.clone()),
                // Inside an `if` or a subshell, cigen keeps the places where a command failed:
                // errexit is ignored there when the `if` or subshell is in a `&&` or `||` list.
                Move::End => list.end(errexit && frames.is_empty()),
                Move::If => {
                    let (ran, skipped_succeeded, skipped_failed) = list.next_command();
                    frames.push(Frame::If {
                        exits: (Places::new(), Places::new()),
                        otherwise: Places::new(),
                        skipped: (skipped_succeeded, skipped_failed),
                    });
                    list = List::starting(ran);
                }
                Move::Then | Move::Elif | Move::Else | Move::Fi => {
                    let Some(Frame::If {
                        exits, otherwise, ..
                    }) = frames.last_mut()
                    else {
                        self.unplaced.insert("an `if` cigen can't read".to_string());
                        return reached;
                    };
                    if let Move::Then = step {
                        *otherwise = list.failed();
                        list = List::starting(list.succeeded.clone());
                    } else {
                        // A branch ends: its status is its last command's. With no `else`, the
                        // `if` succeeds where no condition held.
                        list.end(false);
                        exits.0.extend(list.succeeded.iter().cloned());
                        exits.1.extend(list.carried.iter().cloned());
                        list = List::starting(std::mem::take(otherwise));
                    }
                    if let Move::Fi = step {
                        let Some(Frame::If { exits, skipped, .. }) = frames.pop() else {
                            unreachable!("the frame was just matched");
                        };
                        let (mut succeeded, failed) = exits;
                        succeeded.extend(list.succeeded);
                        list = List::default();
                        list.ran(skipped, succeeded, failed);
                    }
                }
                Move::Open => {
                    let (ran, skipped_succeeded, skipped_failed) = list.next_command();
                    frames.push(Frame::Subshell {
                        ran: ran.clone(),
                        skipped: (skipped_succeeded, skipped_failed),
                        errexit,
                    });
                    list = List::starting(ran);
                }
                Move::Close => {
                    let Some(Frame::Subshell {
                        ran,
                        skipped,
                        errexit: outer,
                    }) = frames.pop()
                    else {
                        self.unplaced.insert("a `)` with no subshell".to_string());
                        return reached;
                    };
                    errexit = outer;
                    let mut done = List::default();
                    done.ran(skipped, ran.clone(), ran);
                    list = done;
                }
                Move::Lost(written) => {
                    self.unplaced.insert(quoted(written));
                    return reached;
                }
                Move::Unreadable(why) => {
                    self.unplaced.insert(why.clone());
                    return reached;
                }
            }
            let all = list.all();
            if all.len() > MAX_PLACES {
                self.unplaced.insert(format!(
                    "more than {MAX_PLACES} places the script may be in after its `cd`s"
                ));
                return reached;
            }
            reached.extend(all.into_iter().map(|place| place.at));
            for frame in &frames {
                if let Frame::If {
                    exits, otherwise, ..
                } = frame
                {
                    let (succeeded, failed) = exits;
                    reached.extend(
                        succeeded
                            .iter()
                            .chain(failed)
                            .chain(otherwise)
                            .map(|place| place.at.clone()),
                    );
                }
            }
        }
        reached
    }

    /// `place` after `step`, or None (noted as unplaced) when it can't be placed.
    fn moved(&mut self, place: &Where, step: &Move) -> Option<Where> {
        let mut next = place.clone();
        let to = match step {
            Move::Cd(target) | Move::Push(target) => {
                match self.rules.directory(&place.at, target) {
                    Place::Inside(dir) => {
                        if matches!(step, Move::Push(_)) {
                            next.stack.push(place.at.clone());
                        }
                        dir
                    }
                    Place::Unknown => {
                        self.unplaced.insert(quoted(target));
                        return None;
                    }
                }
            }
            Move::Pop => match next.stack.pop() {
                Some(dir) => dir,
                None => {
                    self.unplaced.insert("`popd` with no `pushd`".to_string());
                    return None;
                }
            },
            Move::Back => match place.previous.clone() {
                Some(dir) => dir,
                None => {
                    self.unplaced
                        .insert("`cd -` with no directory before".to_string());
                    return None;
                }
            },
            _ => unreachable!("only moves change directory"),
        };
        next.previous = Some(std::mem::replace(&mut next.at, to));
        Some(next)
    }
}
