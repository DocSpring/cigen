//! Where a mount's source is, after the step's rules root it (`Rules::rooted`: the workspace's
//! spellings, and on CircleCI the job's working directory, as [`ROOT`]): in the project, outside
//! it, or somewhere that may hold the checkout, which cigen can't tell apart from the project.
//!
//! The checkout sits under folders a mount can name whole: `/`, a home folder (GitHub's hosted
//! runners check out to `$HOME/work/<repo>/<repo>`), any `work` under a home folder, a
//! self-hosted runner's `_work` anywhere, a container job's `/__w` and a Docker action's
//! `/github/workspace`. On CircleCI the checkout is the job's working directory, which the rules
//! root; any other home or absolute path is unknown there, as `Rules` says, but the system's
//! own folders (`/tmp`, `/var/run/docker.sock`) can't hold it on either provider.

use crate::inputs::paths::{ROOT, Rules, UNREADABLE};

/// Where a mount's source is.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::inputs::steps) enum Place {
    /// In the project, relative to the step's folder or from [`ROOT`].
    Project(String),
    /// Outside the project: nothing of the commit's.
    Outside,
    /// Somewhere cigen can't place, and why.
    Unknown(String),
}

/// The step's own folder, spelled as the shell gives it.
const HERE: &[&str] = &["$PWD", "${PWD}", "$(pwd)", "`pwd`"];

/// A home folder, spelled as the shell gives it.
const HOME: &[&str] = &["$HOME", "${HOME}", "~"];

/// The runner's folders outside the project, which a mount may name freely.
const RUNNER: &[&str] = &[
    "$RUNNER_TEMP",
    "${RUNNER_TEMP}",
    "$RUNNER_TOOL_CACHE",
    "${RUNNER_TOOL_CACHE}",
    "${{ runner.temp }}",
    "${{ runner.tool_cache }}",
];

/// The system's own folders, which hold no checkout on any runner.
const SYSTEM: &[&str] = &[
    "tmp", "var", "dev", "proc", "sys", "etc", "usr", "run", "bin", "sbin", "lib", "nix", "snap",
];

/// What follows `prefix` at the start of `text`, if it's there and ends at a `/` or the end.
fn after<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = text.strip_prefix(prefix)?;
    (rest.is_empty() || rest.starts_with('/')).then_some(rest)
}

/// The folder names of a path, without empty ones or `.`.
fn components(path: &str) -> Vec<&str> {
    path.split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect()
}

/// Whether `path` starts with a Windows drive: `C:`, `C:\…`, `C:/…`, or Git Bash's `/c/…`.
fn windows_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    let letter = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_alphabetic);
    let drive = letter(0) && bytes.get(1) == Some(&b':');
    let git_bash =
        bytes.first() == Some(&b'/') && letter(1) && matches!(bytes.get(2), None | Some(b'/'));
    drive || git_bash || path.starts_with("\\\\")
}

fn unknown(source: &str, why: &str) -> Place {
    Place::Unknown(format!("`{source}`, a container mount {why}"))
}

/// Where the mount source `source`, as written, is under `rules`.
pub(in crate::inputs::steps) fn place(source: &str, rules: &Rules) -> Place {
    if let Some(why) = source.strip_prefix(UNREADABLE) {
        return Place::Unknown(why.to_string());
    }
    let rooted = rules.rooted(source);
    if rooted.starts_with(ROOT) {
        return Place::Project(rooted);
    }
    if let Some(rest) = HERE.iter().find_map(|here| after(&rooted, here)) {
        return place(&format!(".{rest}"), rules);
    }
    // A `..` out of a folder outside the project may climb back into it (`/tmp/../home/runner`,
    // `$RUNNER_TEMP/..`): judged by its first folder, it would be outside.
    if rooted.starts_with(['/', '~', '$', '`']) && components(&rooted).contains(&"..") {
        return unknown(source, "that climbs with `..` from outside the project");
    }
    // A Windows drive (`D:\a\r\r`, `D:/a`, Git Bash's `/d/a`) holds a Windows runner's checkout.
    if windows_drive(&rooted) {
        return unknown(source, "on a Windows drive, which may hold the checkout");
    }
    if rooted.starts_with(['/', '~', '$']) && rules.holds_working_directory(&rooted) {
        return unknown(source, "that holds the job's working directory");
    }
    if RUNNER
        .iter()
        .any(|dir| after(&rooted.to_ascii_lowercase(), &dir.to_ascii_lowercase()).is_some())
    {
        return Place::Outside;
    }
    let parts = components(&rooted);
    if parts.iter().any(|part| part.eq_ignore_ascii_case("_work")) {
        return unknown(source, "that may hold a self-hosted runner's checkout");
    }
    if let Some(rest) = HOME.iter().find_map(|home| after(&rooted, home)) {
        let below = components(rest);
        let checkout = below
            .first()
            .is_none_or(|dir| dir.eq_ignore_ascii_case("work"));
        return if rules.circleci() || checkout {
            unknown(
                source,
                "that may hold the checkout (a hosted runner's is `$HOME/work`)",
            )
        } else {
            Place::Outside
        };
    }
    if rooted.starts_with('/') {
        let system = parts.first().is_some_and(|first| SYSTEM.contains(first));
        if system {
            return Place::Outside;
        }
        if rules.circleci() {
            return unknown(source, "that may hold the checkout");
        }
        let holds = match parts.as_slice() {
            [] => true,
            ["home" | "Users", rest @ ..] => rest.len() < 2 || rest[1].eq_ignore_ascii_case("work"),
            ["root", rest @ ..] => rest
                .first()
                .is_none_or(|dir| dir.eq_ignore_ascii_case("work")),
            ["__w" | "github", ..] => true,
            _ => false,
        };
        return if holds {
            unknown(source, "that may hold the checkout")
        } else {
            Place::Outside
        };
    }
    if rooted.contains(['$', '`', '*', '?', '[', '{', '~']) {
        return unknown(source, "cigen can't place");
    }
    Place::Project(rooted)
}
