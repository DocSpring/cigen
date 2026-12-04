//! The first pass over a script: following its moves in order, as the shell would.

use super::Walk;
use crate::inputs::paths::{Move, Place, ROOT};
use crate::schema::Job;
use std::collections::BTreeSet;

impl Walk<'_> {
    /// Follows `moves` in order from `start`, as the shell would, and returns every directory
    /// it reaches. At the first move it can't follow it notes it as unplaced and stops: where
    /// the script goes after that is unknown.
    pub(super) fn follow(&mut self, moves: &[Move], start: &str) -> BTreeSet<String> {
        let mut reached = BTreeSet::new();
        let mut at = start.to_string();
        // `OLDPWD`, the `pushd` stack, and what each open subshell will restore.
        let mut previous: Option<String> = None;
        let mut stack: Vec<String> = Vec::new();
        let mut subshells: Vec<(String, Option<String>, Vec<String>)> = Vec::new();
        for step in moves {
            match step {
                Move::Cd(target) | Move::Push(target) => match self.rules.directory(&at, target) {
                    Place::Inside(dir) => {
                        if matches!(step, Move::Push(_)) {
                            stack.push(at.clone());
                        }
                        previous = Some(std::mem::replace(&mut at, dir));
                    }
                    Place::Unknown => {
                        self.unplaced.insert(quoted(target));
                        return reached;
                    }
                },
                Move::Pop => match stack.pop() {
                    Some(dir) => previous = Some(std::mem::replace(&mut at, dir)),
                    None => {
                        self.unplaced.insert("`popd` with no `pushd`".to_string());
                        return reached;
                    }
                },
                Move::Back => match previous.take() {
                    Some(dir) => previous = Some(std::mem::replace(&mut at, dir)),
                    None => {
                        self.unplaced
                            .insert("`cd -` with no directory before".to_string());
                        return reached;
                    }
                },
                Move::Open => subshells.push((at.clone(), previous.clone(), stack.clone())),
                Move::Close => match subshells.pop() {
                    Some(state) => (at, previous, stack) = state,
                    None => {
                        self.unplaced.insert("a `)` with no subshell".to_string());
                        return reached;
                    }
                },
                Move::Lost(written) => {
                    self.unplaced.insert(quoted(written));
                    return reached;
                }
            }
            reached.insert(at.clone());
        }
        reached
    }
}

/// `text` as written, in backticks, with the workspace shown as `<workspace>`.
pub(super) fn quoted(text: &str) -> String {
    format!("`{}`", text.replace(ROOT, "<workspace>"))
}

/// Whether a step's `shell` is PowerShell or cmd, where a backslash separates paths.
pub(super) fn is_windows_shell(shell: &str) -> bool {
    let shell = shell.to_ascii_lowercase();
    ["pwsh", "powershell", "cmd"].iter().any(|name| {
        shell
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| word == *name)
    })
}

/// Whether the job runs on a Windows runner (its image or `runs-on` names one).
pub(super) fn runs_on_windows(job: &Job) -> bool {
    let runs_on = job
        .github
        .as_ref()
        .and_then(|block| block.get("runs-on"))
        .map(|value| serde_yaml::to_string(value).unwrap_or_default())
        .unwrap_or_default();
    [job.image.as_str(), runs_on.as_str()]
        .iter()
        .any(|label| label.to_ascii_lowercase().contains("windows"))
}
