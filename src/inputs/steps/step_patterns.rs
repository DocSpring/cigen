//! Why a step adds a pattern of tracked files to the job's inputs, and which step it is (#905):
//! `cigen explain` shows both beside the pattern.

use super::Walk;

/// Why a step's pattern is an input, and the step, as messages name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepPattern {
    pub reason: &'static str,
    /// `` step 3 `Link gems` ``, or `None` outside a step
    pub step: Option<String>,
}

/// A glob a `compgen -G` lists: whether a tracked file matches it decides the step.
pub const LISTED: &str = "listed by `compgen -G`";
/// A glob among the words of a step cigen didn't read (trusted, or set aside).
pub const UNREAD_GLOB: &str = "a glob in a step cigen didn't read";
/// A tracked directory a step cigen didn't read names: every file under it counts.
pub const UNREAD_DIRECTORY: &str = "a directory named by a step cigen didn't read";
/// A project folder a step gives a project script it runs (`tools/check.sh tools`), which may
/// read or run any file in it (#664).
pub const FOLDER_GIVEN: &str = "a folder a step gives a script";
/// A step cigen didn't read sources a script or runs `eval`, which may change what every later
/// word means (#903): the whole project counts.
pub const SOURCES: &str = "a step cigen didn't read sources a script or runs `eval`";
/// A script a step cigen didn't read sources, which only exports literals (#904): the step reads
/// as if it weren't sourced, and the script is an input.
pub const SOURCED: &str = "a script of literal exports a step cigen didn't read sources";
/// The directories a git hook runner a step runs takes hook scripts from (`.lefthook/`, #544).
pub const HOOK_SCRIPTS: &str = "hook scripts a git hook runner the step runs may run";

impl Walk<'_> {
    /// Adds `pattern` to the job's inputs for `reason`, from the step being read. A pattern two
    /// steps add carries the first one's reason: steps are read in order, so it's deterministic.
    pub(super) fn add_pattern(&mut self, pattern: String, reason: &'static str) {
        let step = self.origin.as_ref().map(|origin| origin.label.clone());
        self.pattern_reasons
            .entry(pattern.clone())
            .or_insert(StepPattern { reason, step });
        self.patterns.insert(pattern);
    }
}
