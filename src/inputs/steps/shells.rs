//! Which shell a step runs in, reading a working directory as that shell would, and showing
//! what cigen can't place.

use super::{BACKSLASH, Walk};
use crate::inputs::paths::{self, Place, ROOT, Shell, unquote};
use crate::schema::Job;

/// Variables that change what a step's shell runs before its script (`BASH_ENV`, `ENV`), where
/// `cd` goes, or which program a command word runs (`PATH`), and the runner's own (the
/// workspace, its output files), which the grammar reads as fixed: set in an `env:`, they make the
/// job unplaced.
const SHELL_VARIABLES: &[&str] = &[
    "BASH_ENV",
    "ENV",
    "CDPATH",
    "OLDPWD",
    "DIRSTACK",
    "HOME",
    "PWD",
    "PATH",
    "GITHUB_WORKSPACE",
    "RUNNER_TEMP",
    "RUNNER_TOOL_CACHE",
    "GITHUB_OUTPUT",
    "GITHUB_STEP_SUMMARY",
    "GITHUB_STATE",
];

impl Walk<'_> {
    /// Notes the job as unplaced for each of `vars` (an `env:` block's names and values, None
    /// for one that isn't a string) that its shell reads, or that a program reads and that may
    /// name a file in the project (`RUSTC_WRAPPER: tools/x.sh`, `NODE_OPTIONS: --require ./x.js`).
    pub(super) fn env_vars<'k>(
        &mut self,
        vars: impl IntoIterator<Item = (&'k str, Option<&'k str>)>,
    ) {
        for (key, value) in vars {
            if SHELL_VARIABLES.contains(&key) {
                self.unplaced.insert(format!("`{key}` set in an `env:`"));
            }
            // A lefthook config cigen doesn't read (#544).
            if key == "LEFTHOOK_CONFIG" {
                self.unplaced.insert(format!("`{key}` set in an `env:`"));
            }
            // Any step may then print `::set-env` or `::add-path`, from a script cigen doesn't
            // read or a format it can't see (#532).
            let off = value.is_some_and(|value| value.trim().eq_ignore_ascii_case("false"));
            if key == paths::UNSECURE_COMMANDS && !off {
                self.unplaced.insert(format!(
                    "`{key}` set in an `env:`, which lets any step change later steps' `PATH` and \
                     environment with `::set-env` or `::add-path`"
                ));
            }
            // A module resolved it, and hashes what it names (the go module's `GOWORK`).
            let resolved = (self.resolved_env.iter())
                .any(|(name, set)| name == key && value.map(str::trim) == Some(set.as_str()));
            let rooted = |text: &str| self.rules.rooted(text);
            if !resolved && !paths::wrapper_safe(key, value.unwrap_or(""), &rooted) {
                self.unplaced.insert(format!(
                    "`{key}`, a program another one runs or a file that may be in the checkout, set in an `env:`"
                ));
            }
        }
    }

    /// The shell a `shell:` value names, noting the job as unplaced when cigen doesn't read it.
    pub(super) fn shell(&mut self, text: &str) -> Option<Shell> {
        let shell = shell_named(text);
        if shell.is_none() {
            self.unplaced
                .insert(format!("a `shell:` cigen doesn't read ({})", quoted(text)));
        }
        shell
    }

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
        if self.root.is_some_and(|root| {
            let made = &self.outside_written.borrow().made_links;
            crate::inputs::paths::pops_a_link(root, "", &own, made)
        }) {
            self.unplaced
                .insert(format!("`{own}`, a `..` after a symbolic link"));
            return None;
        }
        Some(self.rules.directory("", &own))
    }
}

/// The shell a `shell:` value names, or None for one cigen doesn't read. GitHub runs `bash` as
/// `bash -eo pipefail` and `sh` as `sh -e`; PowerShell and cmd don't stop at a failing command.
/// A custom `bash` or `sh` command is read only with options that don't change where its script
/// starts or what it runs first (`-e`, `-o pipefail`, `--noprofile`, `--norc`, `{0}`): a wrapper
/// such as `env -C tools bash -e {0}`, `--login` (which reads a profile) or another program
/// isn't. PowerShell and cmd are read only by name.
pub(super) fn shell_named(shell: &str) -> Option<Shell> {
    let lower = shell.to_ascii_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    let program = words
        .first()
        .map(|word| word.rsplit(['/', '\\']).next().unwrap_or(word))
        .unwrap_or_default();
    let program = program.trim_end_matches(".exe");
    let windows = matches!(program, "pwsh" | "powershell" | "cmd" | "%comspec%");
    if windows {
        return (words.len() == 1).then_some(Shell {
            windows: true,
            errexit: false,
            subshell_pipes: false,
        });
    }
    if !matches!(program, "bash" | "sh") {
        return None;
    }
    const OPTIONS: &[&str] = &["errexit", "nounset", "xtrace", "pipefail", "verbose"];
    let mut errexit = words.len() == 1;
    let mut rest = words[1..].iter();
    while let Some(word) = rest.next() {
        match *word {
            "{0}" | "--noprofile" | "--norc" => {}
            "-o" => match rest.next() {
                Some(option) if OPTIONS.contains(option) => errexit |= *option == "errexit",
                _ => return None,
            },
            flags if flags.starts_with('-') && flags.len() > 1 => {
                let flags = &flags[1..];
                let (letters, names_option) = match flags.strip_suffix('o') {
                    Some(letters) => (letters, true),
                    None => (flags, false),
                };
                if !letters.chars().all(|flag| "euxv".contains(flag)) {
                    return None;
                }
                errexit |= letters.contains('e');
                if names_option {
                    match rest.next() {
                        Some(option) if OPTIONS.contains(option) => {
                            errexit |= *option == "errexit";
                        }
                        _ => return None,
                    }
                }
            }
            _ => return None,
        }
    }
    Some(Shell {
        windows: false,
        errexit,
        subshell_pipes: true,
    })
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
