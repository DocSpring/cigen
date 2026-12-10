//! Files a step names that write an environment file (`$GITHUB_PATH`) where cigen can't read
//! the write (#523).

use super::Walk;
use std::path::Path;

impl Walk<'_> {
    /// Notes for later steps that the file `relative` a step's `script` names mentions an
    /// environment file (`$GITHUB_PATH`): a script that writes one changes their `PATH` or
    /// environment where cigen can't read it (#523). One cigen can't read counts as one that does.
    pub(super) fn notes_env_file(&self, script: bool, root: &Path, relative: &str) {
        if !script {
            return;
        }
        let mentions = match crate::tree::read_to_string(root, Path::new(relative)) {
            Ok(Some(text)) => crate::inputs::paths::mentions_env_file(&text),
            Ok(None) => false,
            Err(_) => true,
        };
        if mentions {
            let mut carried = self.outside_written.borrow_mut();
            carried.env_file = true;
            carried.left.env_file = true;
        }
    }
}
