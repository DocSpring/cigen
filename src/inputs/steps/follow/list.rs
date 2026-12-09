//! What a list of commands reached, by how its last command went.

use super::Places;
use crate::inputs::paths::Move;

/// The places a list may have reached, by how its last command went: `succeeded`, `failed`
/// where it was skipped after an earlier failure (`carried`), and `failed` where it ran and
/// failed (`fresh`): under errexit, the script stops there at the end of the list.
#[derive(Debug, Clone, Default)]
pub(super) struct List {
    pub(super) succeeded: Places,
    pub(super) carried: Places,
    pub(super) fresh: Places,
    /// `&&` or `||` before the next command
    pub(super) operator: Option<Move>,
}

impl List {
    pub(super) fn starting(places: Places) -> Self {
        Self {
            succeeded: places,
            ..Self::default()
        }
    }

    pub(super) fn all(&self) -> Places {
        let mut all = self.succeeded.clone();
        all.extend(self.carried.iter().cloned());
        all.extend(self.fresh.iter().cloned());
        all
    }

    pub(super) fn failed(&self) -> Places {
        self.carried.union(&self.fresh).cloned().collect()
    }

    /// Where the next command runs, and the places it's skipped at, by how they last went.
    pub(super) fn next_command(&mut self) -> (Places, Places, Places) {
        match self.operator.take() {
            Some(Move::And) => (self.succeeded.clone(), Places::new(), self.failed()),
            Some(Move::Or) => (self.failed(), self.succeeded.clone(), Places::new()),
            _ => (self.all(), Places::new(), Places::new()),
        }
    }

    /// Records a command that ran at `ran` and was skipped elsewhere: it succeeded at
    /// `succeeded` and failed at `failed`.
    pub(super) fn ran(&mut self, skipped: (Places, Places), succeeded: Places, failed: Places) {
        let (skipped_succeeded, skipped_failed) = skipped;
        self.succeeded = skipped_succeeded.union(&succeeded).cloned().collect();
        self.carried = skipped_failed;
        self.fresh = failed;
    }

    /// The end of a list: under errexit, the script stopped where its last command failed.
    /// The list's status stays, for an `if` or a `||` after it.
    pub(super) fn end(&mut self, errexit: bool) {
        let fresh = std::mem::take(&mut self.fresh);
        if !errexit {
            self.carried.extend(fresh);
        }
    }
}
