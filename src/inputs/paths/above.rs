//! Paths above the workspace root, which a download or a `cd` may name (#731, #738's review).

use super::{ROOT, Rules, join};
use once_cell::sync::Lazy;
use regex::Regex;

/// The workspace's parent, as GitHub names it (`$RUNNER_WORKSPACE`, `${{ runner.workspace }}`),
/// or as the directory above the root (`$(dirname "$GITHUB_WORKSPACE")`, already
/// [`Rules::rooted`]), at the start of a word and before a `/` or its end.
static WORKSPACE_PARENT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(concat!(
        r#"^(?:(?i:\$\{\{\s*runner\.workspace\s*\}\})|\$\{RUNNER_WORKSPACE\}|\$RUNNER_WORKSPACE\b"#,
        r#"|\$\(dirname\s+"?/:workspace:/?"?\s*\)|`dirname\s+"?/:workspace:/?"?\s*`)(?:/|$)"#,
    ))
    .expect("a valid regex")
});

/// A variable or an expression whose value cigen can't see (`$RUNNER_TOOL_CACHE`, `${X}`,
/// `${{ matrix.dir }}`). A command's output (`$(mktemp -d)`) isn't one: it's most often a
/// temporary directory, which the strict reader places apart.
static UNSEEN_VARIABLE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\$(\{|[A-Za-z_])").expect("a valid regex"));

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

    /// Whether a `cd` or a working directory to `text` from `base` leaves the project:
    /// [`Rules::above_root`], a plain relative path that climbs past the root (`cd ..` there),
    /// the home directory or one in it (`cd ~`, a bare `cd`, `$HOME/x`, #746), or an absolute
    /// path that isn't a temporary directory (`cd /`, `cd /etc`, `cd /tmp/../etc`). A download
    /// there lands outside the project.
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
        // `..` in an absolute path climbs before the prefix is checked: `/tmp/../etc` is `/etc`
        // (#757).
        let rooted = match rooted.starts_with('/') && !rooted.starts_with(ROOT) {
            true => lexical(&rooted),
            false => rooted,
        };
        let temporary = (self.temporary().iter())
            .any(|temp| rooted.starts_with(temp) || temp.strip_suffix('/') == Some(&rooted));
        let absolute = rooted.starts_with('/') && !rooted.starts_with(ROOT) && !temporary;
        self.above_root(text) || (plain && join(base, text).is_none()) || home || absolute
    }

    /// [`Rules::leaves_project`] for a `cd`, where a value cigen can't see counts as leaving
    /// too (`cd "$RUNNER_TOOL_CACHE"`, #757): only the workspace and the temporary directories
    /// by name are known. A working directory isn't held to it: a matrix value there is most
    /// often a project folder.
    pub(in crate::inputs) fn cd_leaves_project(&self, base: &str, text: &str) -> bool {
        if self.leaves_project(base, text) {
            return true;
        }
        let text = text.trim().trim_matches(['"', '\'']);
        let rooted = self.rooted(text);
        let temporary = (self.temporary().iter())
            .any(|temp| rooted.starts_with(temp) || temp.strip_suffix('/') == Some(&rooted));
        UNSEEN_VARIABLE.is_match(&rooted) && !rooted.starts_with(ROOT) && !temporary
    }

    /// Whether a `cd` to `text`, made where cigen can't follow the script (after a `cd` into a
    /// temporary directory), takes it somewhere other than a temporary directory or the project:
    /// a relative path from there (`cd ..` from `/tmp` is `/`), or any other place (#757).
    pub(in crate::inputs) fn cd_from_unknown_leaves(&self, text: &str) -> bool {
        let text = text.trim().trim_matches(['"', '\'']);
        let rooted = self.rooted(text);
        if rooted.starts_with(ROOT) && !self.above_root(text) {
            return false;
        }
        if rooted.starts_with('/') {
            let resolved = lexical(&rooted);
            let temporary = (self.temporary().iter()).any(|temp| {
                resolved.starts_with(temp) || temp.strip_suffix('/') == Some(&resolved)
            });
            return !temporary;
        }
        // A temporary directory by its variable (`cd "$RUNNER_TEMP/x"`) stays in one, and so
        // does a relative path that doesn't climb (`cd build`). A climb, the home directory or a
        // variable cigen can't see goes where it can't tell.
        let temporary = (self.temporary().iter())
            .any(|temp| rooted.starts_with(temp) || temp.strip_suffix('/') == Some(&rooted));
        let climbs = rooted.split('/').any(|part| part == "..");
        let home = rooted.is_empty() || rooted.starts_with('~');
        match temporary {
            true => climbs,
            false => climbs || home || UNSEEN_VARIABLE.is_match(&rooted),
        }
    }
}

/// An absolute path with `.` and `..` resolved by its text, as the shell's `cd` does.
fn lexical(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    let trailing = path.ends_with('/') && !parts.is_empty();
    format!("/{}{}", parts.join("/"), if trailing { "/" } else { "" })
}
