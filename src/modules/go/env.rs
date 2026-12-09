//! `GOWORK` in an `env:` block the job's steps run with (`crate::modules::job_env`: the job's,
//! a step's, or a `github:` block's), which points the go command at a workspace file
//! other than the `go.work` it would find: that file, the `.sum` beside it and the modules it uses
//! are inputs, as a found `go.work`'s are, so a change to them reruns the job.
//!
//! cigen can hash the file only when it can tell which one it is: a path in the repository,
//! written as `${{ github.workspace }}/<path>` (the go command takes `GOWORK` only as an absolute
//! path). Any other value (a relative or absolute path, `~`, a variable, another expression) is
//! an error saying how to write it. `GOWORK=off` turns workspace mode off.
//!
//! `GOWORK` set to a file any other way (for one command, exported, through `$GITHUB_ENV`), or
//! in a job without the module, makes the hash used once (`crate::inputs`' wrappers), so the
//! job runs (`off` is fine anywhere: the go command then reads less); so do `GOENV` and `-modfile=` in `GOFLAGS` naming a file that may be in the checkout.
use crate::modules::paths;
use anyhow::{Result, bail};

/// How the go command finds `go.work`.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Workspace {
    /// In `path` or the nearest folder above it.
    Find,
    /// Not at all: `GOWORK=off`.
    Off,
    /// The file `GOWORK` names, relative to the project root.
    File(String),
}

/// Characters that make a value a variable, a home directory or a pattern in the inputs.
const UNREADABLE: &[char] = &['$', '~', '*', '?', '[', '{', '}', '!', '\\', '\''];

/// What `GOWORK` among `vars` (the job's `env:`, then each step's) says.
pub(super) fn workspace(vars: &[(&str, &str)]) -> Result<Workspace> {
    let mut value: Option<&str> = None;
    for (name, set) in vars {
        if *name != "GOWORK" {
            continue;
        }
        let set = set.trim();
        if let Some(earlier) = value
            && earlier != set
        {
            bail!(
                "`GOWORK` is `{earlier}` in one place and `{set}` in another, so the go command reads a different workspace from step to step; set `GOWORK` once, in the job's `env:`"
            );
        }
        value = Some(set);
    }
    let Some(value) = value else {
        return Ok(Workspace::Find);
    };
    if value.is_empty() || value == "auto" {
        return Ok(Workspace::Find);
    }
    if value == "off" {
        return Ok(Workspace::Off);
    }
    let compact: String = value.chars().filter(|c| !c.is_whitespace()).collect();
    let file = compact
        .strip_prefix("${{github.workspace}}/")
        .filter(|rest| !rest.contains(UNREADABLE))
        .and_then(|rest| paths::relative(".", rest))
        .filter(|file| file != ".");
    match file {
        Some(file) => Ok(Workspace::File(file)),
        None if !value.starts_with('/') && !value.contains(UNREADABLE) => bail!(
            "`GOWORK` is `{value}`, and the go command takes only an absolute path; write `${{{{ github.workspace }}}}/{value}`, or `off`"
        ),
        None => bail!(
            "`GOWORK` is `{value}`, a file cigen can't find in the repository, so it can't hash it; write a workspace file in the repository as `${{{{ github.workspace }}}}/<path>`, or `off`"
        ),
    }
}

/// The `GOWORK` settings among `vars` when the module takes them ([`workspace`]): the values
/// it resolves and hashes what they name, which the inputs' wrapper rules then accept.
pub fn resolved<'a>(vars: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    if workspace(vars).is_err() {
        return Vec::new();
    }
    (vars.iter().copied())
        .filter(|(name, _)| *name == "GOWORK")
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: &str = "${{ github.workspace }}";

    fn error(vars: &[(&str, &str)]) -> String {
        format!("{:#}", workspace(vars).err().unwrap())
    }

    #[test]
    fn gowork_names_a_workspace_file_or_turns_it_off() {
        let file = format!("{W}/ci/go.work");
        assert_eq!(
            workspace(&[("GOWORK", &file)]).unwrap(),
            Workspace::File("ci/go.work".to_string())
        );
        let compact = "${{github.workspace}}/./ci/go.work";
        assert_eq!(
            workspace(&[("GOWORK", compact)]).unwrap(),
            Workspace::File("ci/go.work".to_string())
        );
        assert_eq!(workspace(&[("GOWORK", "off")]).unwrap(), Workspace::Off);
        assert_eq!(workspace(&[("GOWORK", "")]).unwrap(), Workspace::Find);
        assert_eq!(workspace(&[("GOFLAGS", "-v")]).unwrap(), Workspace::Find);
    }

    #[test]
    fn values_cigen_cant_place_are_errors() {
        // The go command refuses a relative GOWORK.
        assert!(error(&[("GOWORK", "ci/go.work")]).contains("absolute path"));
        for value in [
            "/tmp/go.work",
            "$HOME/go.work",
            "${{ env.WORK }}",
            &format!("{W}/../../x/go.work"),
        ] {
            assert!(
                error(&[("GOWORK", value)]).contains("can't hash"),
                "{value}"
            );
        }
        let twice = error(&[("GOWORK", "off"), ("GOWORK", &format!("{W}/go.work"))]);
        assert!(twice.contains("set `GOWORK` once"), "{twice}");
        // The same value in two places is fine.
        assert!(workspace(&[("GOWORK", "off"), ("GOWORK", "off")]).is_ok());
    }
}
