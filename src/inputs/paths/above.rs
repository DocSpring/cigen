//! Paths above the workspace root, which a download or a `cd` may name (#731, #738's review).

use super::{ROOT, Rules, join};
use once_cell::sync::Lazy;
use regex::Regex;

/// The workspace's parent, as GitHub names it (`$RUNNER_WORKSPACE`, `${{ runner.workspace }}`),
/// or as the directory above the root (`$(dirname "$GITHUB_WORKSPACE")`, already
/// [`Rules::rooted`]), at the start of a word and before a `/` or its end.
static WORKSPACE_PARENT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"^(?:(?i:\$\{\{\s*runner\.workspace\s*\}\})|\$\{RUNNER_WORKSPACE\}|\$RUNNER_WORKSPACE\b|\$\(dirname\s+"?/:workspace:/?"?\s*\)|`dirname\s+"?/:workspace:/?"?\s*`)(?:/|$)"#,
    )
    .expect("a valid regex")
});

impl Rules {
    /// Whether `word` (quotes already removed) names a path above the workspace root: from the
    /// root, climbing above it (`$GITHUB_WORKSPACE/../.npmrc`, #731), or from the workspace's
    /// parent (`$RUNNER_WORKSPACE/x`, `$(dirname "$GITHUB_WORKSPACE")/x`, #738's review).
    pub(super) fn above_root(&self, word: &str) -> bool {
        let rooted = self.rooted(word);
        WORKSPACE_PARENT.is_match(&rooted)
            || (rooted.strip_prefix(ROOT)).is_some_and(|rest| {
                (rest.is_empty() || rest.starts_with('/'))
                    && join("", rest.trim_start_matches('/')).is_none()
            })
    }

    /// Whether a `cd` or a working directory to `text` from `base` leaves the project: [`Rules::above_root`], a plain relative path that climbs past the root
    /// (`cd ..` there), the home directory or one in it (`cd ~`, a bare `cd`, `$HOME/x`, #746), or
    /// an absolute path that isn't a temporary directory (`cd /`, `cd /etc`). A download there
    /// lands outside the project.
    pub(in crate::inputs) fn leaves_project(&self, base: &str, text: &str) -> bool {
        let text = text.trim().trim_matches(['"', '\'']);
        let plain = !text.is_empty()
            && !text.starts_with(['/', '~'])
            && !text.contains(['$', '`', '*', '?', '[', '{', ':', '<', '>', '\\']);
        // Rooted, a CircleCI project in the home directory (`~/project`) is the root.
        let rooted = self.rooted(text);
        let home = ["~", "$HOME", "${HOME}"].iter().any(|home| {
            (rooted.strip_prefix(home)).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        });
        let temporary = (self.temporary().iter())
            .any(|temp| rooted.starts_with(temp) || temp.strip_suffix('/') == Some(&rooted));
        let absolute = rooted.starts_with('/') && !rooted.starts_with(ROOT) && !temporary;
        self.above_root(text) || (plain && join(base, text).is_none()) || home || absolute
    }
}
