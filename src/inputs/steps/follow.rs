//! The first pass over a script: following its moves in order, as the shell would.

use super::Walk;
use super::shells::quoted;
use crate::inputs::paths::{Move, Place};
use std::collections::BTreeSet;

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

/// The places a list may have reached, by how its last command went: `succeeded`, `failed`
/// where it was skipped after an earlier failure (`carried`), and `failed` where it ran and
/// failed (`fresh`): under errexit, the script stops there at the end of the list.
#[derive(Debug, Clone, Default)]
struct List {
    succeeded: Places,
    carried: Places,
    fresh: Places,
    /// `&&` or `||` before the next command
    operator: Option<Move>,
}

impl List {
    fn starting(places: Places) -> Self {
        Self {
            succeeded: places,
            ..Self::default()
        }
    }

    fn all(&self) -> Places {
        let mut all = self.succeeded.clone();
        all.extend(self.carried.iter().cloned());
        all.extend(self.fresh.iter().cloned());
        all
    }

    fn failed(&self) -> Places {
        self.carried.union(&self.fresh).cloned().collect()
    }

    /// Where the next command runs, and the places it's skipped at, by how they last went.
    fn next_command(&mut self) -> (Places, Places, Places) {
        match self.operator.take() {
            Some(Move::And) => (self.succeeded.clone(), Places::new(), self.failed()),
            Some(Move::Or) => (self.failed(), self.succeeded.clone(), Places::new()),
            _ => (self.all(), Places::new(), Places::new()),
        }
    }

    /// Records a command that ran at `ran` and was skipped elsewhere: it succeeded at
    /// `succeeded` and failed at `failed`.
    fn ran(&mut self, skipped: (Places, Places), succeeded: Places, failed: Places) {
        let (skipped_succeeded, skipped_failed) = skipped;
        self.succeeded = skipped_succeeded.union(&succeeded).cloned().collect();
        self.carried = skipped_failed;
        self.fresh = failed;
    }

    /// The end of a list: under errexit, the script stopped where its last command failed.
    /// The list's status stays, for an `if` or a `||` after it.
    fn end(&mut self, errexit: bool) {
        let fresh = std::mem::take(&mut self.fresh);
        if !errexit {
            self.carried.extend(fresh);
        }
    }
}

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
    /// Notes the job as unplaced when a write target of the command at `index` climbs out of
    /// the project from a place it runs in (`Carried::climbs`, #551), and takes that command's
    /// climbs out of `climbs`.
    fn climbs_out(
        &mut self,
        climbs: &mut Vec<(usize, String)>,
        index: usize,
        ran: &Places,
    ) -> bool {
        let (here, rest): (Vec<_>, Vec<_>) = std::mem::take(climbs)
            .into_iter()
            .partition(|(at, _)| *at == index);
        *climbs = rest;
        let out = (here.iter()).find_map(|(_, path)| {
            ran.iter()
                .find_map(|place| crate::inputs::paths::climbs_out(&place.at, path))
        });
        if let Some(why) = &out {
            self.unplaced.insert(why.clone());
        }
        out.is_some()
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
        climbs: &mut Vec<(usize, String)>,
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
                            None => return reached,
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
