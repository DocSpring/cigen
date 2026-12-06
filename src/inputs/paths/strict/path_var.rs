//! `PATH` decides which program a literal command word runs: a project directory in front of it
//! (`PATH="$PWD/tools:$PATH" run_me.sh`, or `echo "$GITHUB_WORKSPACE/tools" >> "$GITHUB_PATH"`
//! for later steps) runs a script cigen never sees named. A change to `PATH` is read only when
//! every entry is outside the project: `$PATH` itself, or a runner directory (`$HOME`,
//! `$RUNNER_TEMP`, `$RUNNER_TOOL_CACHE`) or an absolute path, with a plain rest.

use crate::inputs::paths::ROOT;

/// Variables an entry may start with: directories the runner sets, outside the checkout.
const RUNNER_DIRECTORIES: &[&str] = &["HOME", "RUNNER_TEMP", "RUNNER_TOOL_CACHE"];

/// Where the checkout lives on a runner, written out: an absolute path under one is the project.
const CHECKOUTS: &[&str] = &["/home/runner/work", "/__w", "/github/workspace"];

/// Whether `value` (a `PATH` value, or a line for `$GITHUB_PATH` with `single`) only adds
/// directories outside the project, `rooted` reading the workspace's spellings as [`ROOT`].
pub(super) fn safe(value: &str, single: bool, rooted: &dyn Fn(&str) -> String) -> bool {
    let value = value
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(value);
    if single {
        return value != "$PATH" && entry(value, rooted);
    }
    value.split(':').all(|part| entry(part, rooted))
}

/// One entry: `$PATH`, or a runner directory or absolute path with a plain rest, outside the
/// checkout. An empty entry or a relative one is the current directory.
fn entry(part: &str, rooted: &dyn Fn(&str) -> String) -> bool {
    if part == "$PATH" || part == "${PATH}" {
        return true;
    }
    if rooted(part).starts_with(ROOT) || part.contains("..") {
        return false;
    }
    let rest = match part.strip_prefix('$') {
        Some(after) => {
            let (name, rest) = match after.strip_prefix('{') {
                Some(inner) => match inner.split_once('}') {
                    Some(split) => split,
                    None => return false,
                },
                None => {
                    let end = after
                        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                        .unwrap_or(after.len());
                    after.split_at(end)
                }
            };
            if !RUNNER_DIRECTORIES.contains(&name) {
                return false;
            }
            rest
        }
        None if part.starts_with('/') => {
            if CHECKOUTS.iter().any(|checkout| part.starts_with(checkout)) {
                return false;
            }
            part
        }
        None => return false,
    };
    rest.chars()
        .all(|c| c.is_ascii_alphanumeric() || "_-./+@".contains(c))
}

#[cfg(test)]
mod tests {
    use super::safe;
    use crate::inputs::paths::Rules;

    #[test]
    fn only_directories_outside_the_project_may_join_path() {
        let github = Rules::default();
        let rooted = |text: &str| github.rooted(text);
        for value in [
            "$HOME/.cargo/bin:$PATH",
            "\"${HOME}/.local/bin:$PATH\"",
            "$RUNNER_TOOL_CACHE/go/bin:$PATH",
            "/usr/local/go/bin:$PATH",
        ] {
            assert!(safe(value, false, &rooted), "{value}");
        }
        for value in [
            "$PWD/tools:$PATH",
            "tools:$PATH",
            ":$PATH",
            "$PATH:",
            ".:$PATH",
            "$GITHUB_WORKSPACE/tools:$PATH",
            "${{ github.workspace }}/tools:$PATH",
            "$(pwd)/tools:$PATH",
            "$HOME/../runner/work/x/tools:$PATH",
            "/home/runner/work/x/x/tools:$PATH",
            "$X:$PATH",
        ] {
            assert!(!safe(value, false, &rooted), "{value}");
        }
        assert!(safe("$HOME/.cargo/bin", true, &rooted));
        assert!(!safe("$GITHUB_WORKSPACE/tools", true, &rooted));
        // On CircleCI the checkout is under the home directory.
        let circleci = Rules::new(Some("~/project"));
        let rooted = |text: &str| circleci.rooted(text);
        assert!(!safe("$HOME/project/tools:$PATH", false, &rooted));
        assert!(safe("$HOME/bin:$PATH", false, &rooted));
    }
}
