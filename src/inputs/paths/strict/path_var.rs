//! `PATH` decides which program a literal command word runs: a project directory in front of it
//! (`PATH="$PWD/tools:$PATH" run_me.sh`, or `echo "$GITHUB_WORKSPACE/tools" >> "$GITHUB_PATH"`
//! for later steps) runs a script cigen never sees named. A change to `PATH` is read only when
//! every entry is outside the project: `$PATH` itself, or a runner directory (`$HOME`,
//! `$RUNNER_TEMP`, `$RUNNER_TOOL_CACHE`) or an absolute path under a system root, with a plain
//! rest. The checkout can be spelled many ways (`$HOME/work/<repo>/<repo>` on GitHub's hosted
//! runners, `/home/runner//work/…`, a self-hosted runner's `_work` anywhere), so the path is
//! read with `.` and doubled slashes dropped, and any `work` under the home directory or `_work`
//! component is refused, as is an absolute path outside [`SYSTEM_ROOTS`].

use crate::inputs::paths::ROOT;

/// Variables an entry may start with: directories the runner sets, outside the checkout.
const RUNNER_DIRECTORIES: &[&str] = &["HOME", "RUNNER_TEMP", "RUNNER_TOOL_CACHE"];

/// The roots an absolute entry may start under: system and home directories. A runner's
/// checkout is elsewhere (`/__w`, `/github/workspace`, a self-hosted runner's own directory), or
/// under a home directory's `work`, which [`entry`] refuses.
const SYSTEM_ROOTS: &[&str] = &[
    "usr", "opt", "bin", "sbin", "snap", "nix", "root", "home", "Users", "Library",
];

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
            let components = components(part);
            let root = components.first().copied().unwrap_or("");
            if !SYSTEM_ROOTS
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(root))
            {
                return false;
            }
            // `/home/<user>/work`, `/Users/<user>/work`: a hosted runner's checkouts.
            let under_home = ["home", "Users"]
                .iter()
                .any(|home| home.eq_ignore_ascii_case(root));
            if under_home && components.get(2).is_some_and(|dir| is_work(dir)) {
                return false;
            }
            // `/root/work`: the same, for a runner that runs as root.
            if root == "root" && components.get(1).is_some_and(|dir| is_work(dir)) {
                return false;
            }
            part
        }
        None => return false,
    };
    if !rest
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "_-./+@".contains(c))
    {
        return false;
    }
    let components = components(rest);
    // `$HOME/work/<repo>/<repo>` is the checkout on GitHub's hosted runners.
    let home = part.starts_with("$HOME") || part.starts_with("${HOME}");
    if home && components.first().is_some_and(|dir| is_work(dir)) {
        return false;
    }
    !components
        .iter()
        .any(|dir| dir.eq_ignore_ascii_case("_work"))
}

/// The directories of `path`, without empty ones (`//`) or `.`.
fn components(path: &str) -> Vec<&str> {
    path.split('/')
        .filter(|dir| !dir.is_empty() && *dir != ".")
        .collect()
}

/// `work`, in any case: a runner's work directory (macOS reads names case-insensitively).
fn is_work(dir: &str) -> bool {
    dir.eq_ignore_ascii_case("work")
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
            "/opt/hostedtoolcache/node/bin:$PATH",
            "/root/.cargo/bin:$PATH",
            "/home/runner/.local/bin:$PATH",
            "$HOME/go/bin:$PATH",
            "/Users/runner/.cargo/bin:$PATH",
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
            "$HOME/work/x/x/tools:$PATH",
            "${HOME}/./work/x/x/tools:$PATH",
            "$HOME//Work/x/x/tools:$PATH",
            "/home/runner//work/x/x/tools:$PATH",
            "/home/runner/./work/x/x/tools:$PATH",
            "/Users/runner/work/x/x/tools:$PATH",
            "/opt/actions-runner/_work/x/x/tools:$PATH",
            "$HOME/actions-runner/_work/x/x/tools:$PATH",
            "$RUNNER_TEMP/../_work/x:$PATH",
            "/__w/x/x/tools:$PATH",
            "/github/workspace/tools:$PATH",
            "/builds/x/tools:$PATH",
            "//home/runner/work/x/x/tools:$PATH",
            "/root/work/x/x/tools:$PATH",
            "/root//WORK/x/x/tools:$PATH",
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
