//! Which shell a step runs in, reading a working directory as that shell would, and showing
//! what cigen can't place.

use super::{BACKSLASH, Walk};
use crate::inputs::paths::{Place, ROOT, Shell, unquote};
use crate::schema::Job;

impl Walk<'_> {
    /// A working directory as written in a step or `defaults.run`, placed from the root. On a
    /// runner whose OS cigen can't tell, one that reads differently with backslashes as escapes
    /// and as separators can't be placed.
    /// None when it was noted as unplaced here.
    pub(super) fn written_directory(&mut self, text: &str, shell: Option<Shell>) -> Option<Place> {
        let read = |windows| unquote(text, windows).map(|own| self.rules.rooted(&own));
        let own = match shell {
            Some(shell) => read(shell.windows),
            None if read(false) != read(true) => {
                self.unplaced.insert(BACKSLASH.to_string());
                return None;
            }
            None => read(false),
        };
        let Some(own) = own else {
            self.unplaced
                .insert("a `working-directory` with a quote that never closes".to_string());
            return None;
        };
        Some(self.rules.directory("", &own))
    }
}

/// The shell a `shell:` value names. GitHub runs `bash` as `bash -eo pipefail` and `sh` as
/// `sh -e`; PowerShell and cmd don't stop at a failing command. A custom command stops only with
/// `-e` (or `-o errexit`) among its options.
pub(super) fn shell_named(shell: &str) -> Shell {
    let lower = shell.to_ascii_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    let program = words
        .first()
        .map(|word| word.rsplit(['/', '\\']).next().unwrap_or(word))
        .unwrap_or_default();
    let program = program.trim_end_matches(".exe");
    let windows = matches!(program, "pwsh" | "powershell" | "cmd" | "%comspec%");
    let errexit = match (program, words.len()) {
        ("bash" | "sh", 1) => true,
        (_, 1) => false,
        _ => {
            !windows
                && words.iter().enumerate().any(|(index, word)| {
                    (word.starts_with('-') && !word.starts_with("--") && word.contains('e'))
                        || (*word == "-o" && words.get(index + 1) == Some(&"errexit"))
                })
        }
    };
    Shell {
        windows,
        errexit,
        subshell_pipes: matches!(program, "bash" | "sh"),
    }
}

/// The shell a job's steps run in with no `shell:` set, from its runner: PowerShell on Windows,
/// GitHub's `bash -e` (and CircleCI's `bash -eo pipefail`) elsewhere, and None when the runner
/// is an expression (`runs-on: ${{ matrix.os }}`) that may be either.
pub(super) fn runner_shell(job: &Job) -> Option<Shell> {
    let runs_on = job
        .github
        .as_ref()
        .and_then(|block| block.get("runs-on"))
        .map(|value| serde_yaml::to_string(value).unwrap_or_default())
        .unwrap_or_default();
    let labels = [job.image.as_str(), runs_on.as_str()];
    if labels
        .iter()
        .any(|label| label.to_ascii_lowercase().contains("windows"))
    {
        Some(Shell {
            windows: true,
            errexit: false,
            subshell_pipes: false,
        })
    } else if labels.iter().any(|label| label.contains("${{")) {
        None
    } else {
        Some(Shell {
            windows: false,
            errexit: true,
            subshell_pipes: true,
        })
    }
}

/// `text` as written, quoted (in backticks, or single quotes when it holds a backtick), with
/// the workspace shown as `<workspace>`, on one line and cut short past 60 characters.
pub(super) fn quoted(text: &str) -> String {
    const LONGEST: usize = 60;
    let text = text.replace(ROOT, "<workspace>");
    let mut text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > LONGEST {
        text = text.chars().take(LONGEST - 1).collect::<String>() + "…";
    }
    if text.contains('`') {
        format!("'{text}'")
    } else {
        format!("`{text}`")
    }
}
