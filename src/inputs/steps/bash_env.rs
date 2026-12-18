//! A CircleCI step that starts by sourcing `$BASH_ENV` again (#918). Each `run` step runs as
//! non-interactive bash with `BASH_ENV` set, so bash has read the file before the step's first
//! command; reading it again there changes nothing. What earlier steps write to it is held to
//! the grammar's `export` and `unset` lines (`strict::env_files`), which read the same twice.
//! Only the step's first command counts: later, a line of the step may have written to it.
//! A step cigen reads leniently (trusted, or in a job that isn't strict) may write anything
//! there (`cd sub`, `export PATH="$PATH:x"`), so after one that mentions `BASH_ENV`, or one
//! that may write an environment file cigen can't read, nothing is blanked.
//!
//! In an image without bash, CircleCI runs the step with `/bin/sh`, which doesn't read
//! `$BASH_ENV` and fails or reads the file on `source`: the variables come from earlier steps
//! cigen hashed either way, so blanking the line reads the step the same.

use super::Walk;

impl Walk<'_> {
    /// Whether what earlier steps of the job wrote to `$BASH_ENV` reads the same sourced twice:
    /// none was read leniently with a mention of it, and none may have written an environment
    /// file cigen can't read.
    pub(super) fn bash_env_clean(&self) -> bool {
        !self.bash_env_unread
            && !self.outside_written.borrow().env_file
            && !(self.writers.iter()).any(|writer| writer.left.env_file)
    }

    /// Notes that a script a step runs (a called command's included), read leniently and with
    /// its reread blanked, mentions `BASH_ENV`: a later step's reread is then read as it stands.
    pub(super) fn notes_bash_env_script(&mut self, script: &str) {
        if self.lenient() && script.contains("BASH_ENV") {
            self.bash_env_unread = true;
        }
    }
}

/// The forms that read `$BASH_ENV` again, each the whole of its line.
const AGAIN: [&str; 4] = [
    "source $BASH_ENV",
    "source \"$BASH_ENV\"",
    ". $BASH_ENV",
    ". \"$BASH_ENV\"",
];

/// `script` with its first command blanked when that command is one of [`AGAIN`], alone on its
/// line, after nothing but blank and comment lines. `None` when it isn't. The line stays, empty,
/// so the step's line numbers don't move.
pub(super) fn without_reread(script: &str) -> Option<String> {
    let mut out = String::new();
    let mut lines = script.split_inclusive('\n');
    for line in lines.by_ref() {
        let text = line.strip_suffix('\n').unwrap_or(line);
        let trimmed = text.trim_matches([' ', '\t']);
        if trimmed.is_empty() || trimmed.starts_with('#') {
            out.push_str(line);
            continue;
        }
        if !AGAIN.contains(&trimmed) {
            return None;
        }
        out.push_str(&line[text.len()..]);
        break;
    }
    out.extend(lines);
    Some(out)
}

/// Whether a step's `shell:` (`None` when it sets none) runs bash.
pub(super) fn bash(shell: Option<&str>) -> bool {
    shell.is_none_or(|shell| {
        let program = shell.split_whitespace().next().unwrap_or_default();
        program.rsplit('/').next() == Some("bash")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_first_command_that_reads_bash_env_again_is_blanked() {
        for (script, expected) in [
            ("source $BASH_ENV\npnpm lint\n", Some("\npnpm lint\n")),
            (
                "# setup\n\n. \"$BASH_ENV\"\nmake\n",
                Some("# setup\n\n\nmake\n"),
            ),
            ("  source \"$BASH_ENV\"  \nmake", Some("\nmake")),
            ("source $BASH_ENV", Some("")),
            // Anything else is read as it stands.
            ("echo x >> $BASH_ENV\nsource $BASH_ENV\n", None),
            ("source $BASH_ENV && make\n", None),
            ("source ${BASH_ENV}\n", None),
            ("source $BASH_ENV; make\n", None),
            ("source $BASH_ENV\r\nmake\n", None),
            ("make\nsource $BASH_ENV\n", None),
            ("source ./env.sh\n", None),
        ] {
            assert_eq!(without_reread(script).as_deref(), expected, "{script:?}");
        }
    }

    #[test]
    fn a_shell_is_bash_by_its_program() {
        assert!(bash(None));
        assert!(bash(Some("/bin/bash -eo pipefail")));
        assert!(bash(Some("bash")));
        assert!(!bash(Some("/bin/sh -eo pipefail")));
        assert!(!bash(Some("/bin/zsh")));
        assert!(!bash(Some("python3")));
    }
}
