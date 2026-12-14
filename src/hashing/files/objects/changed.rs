//! Which files `git diff` finds changed, for the IDs `git hash-object` can't give as `git add` would.

use super::{Repository, git};
use anyhow::Result;

impl Repository {
    /// Which of `paths` (relative to the project directory) `git diff` finds changed against
    /// the index. Its conversion reads the index as `git add`'s does, which `git hash-object`
    /// doesn't: under `core.autocrlf`, a blob with CRLF in the index stays CRLF (git's safe
    /// autocrlf), where `hash-object` turns the checkout's CRLF into LF (#736). Stat checks run
    /// with git's defaults, as the checkout guard's do.
    pub(in super::super) fn changed(
        &self,
        paths: &[String],
    ) -> Result<std::collections::BTreeSet<String>> {
        let top_paths = self.all_top_paths(paths)?;
        let changed = git::changed(&self.top, &top_paths)?;
        Ok(paths
            .iter()
            .zip(&top_paths)
            .filter(|(_, top)| changed.contains(*top))
            .map(|(path, _)| path.clone())
            .collect())
    }
}
