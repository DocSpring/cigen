//! Getting cigen onto the runner for the jobs that run it. By default a job downloads the cigen
//! release that generated the workflow (`cigen::plugin::install`). With
//! `cigen_install: { job: <id> }`, jobs take it from the `cigen-bin` artifact that job uploads
//! instead.
use crate::scripts::{StepScripts, header, run_shared};
use serde_yaml::{Mapping, Value};

/// Where cigen writes the install script jobs share, from the repository's root.
pub(crate) const INSTALL_SCRIPT: &str = ".github/cigen/install.sh";

/// Where cigen writes the script that prepares the `cigen-bin` artifact, from the repository's
/// root.
pub(crate) const PREPARE_SCRIPT: &str = ".github/cigen/prepare.sh";

/// The install script for `version`, as every job runs it, inline or from [`INSTALL_SCRIPT`].
/// `CIGEN_RELEASE_URL` on the runner points it at a mirror of the GitHub releases (same layout:
/// `<url>/v<version>/cigen-<target>.tar.gz` and its `.sha256`). Every job that runs cigen runs
/// this or [`prepare_script`] first, so both keep cigen's state out of `git status`
/// (`cigen::plugin::state_exclude`), whether the job hashes its inputs or not.
fn release_script(version: &str) -> String {
    format!(
        "{}{}",
        cigen::plugin::install::release_script(
            version,
            "${RUNNER_TEMP:-/tmp}/cigen",
            r#"echo "$dir/bin" >> "$GITHUB_PATH""#,
        ),
        cigen::plugin::state_exclude::STATE_EXCLUDE
    )
}

/// Makes the downloaded binaries executable and puts them on `PATH`.
fn prepare_script() -> String {
    format!(
        "set -e\nchmod +x .cigen/bin/*\necho \"$PWD/.cigen/bin\" >> \"$GITHUB_PATH\"\n{}",
        cigen::plugin::state_exclude::STATE_EXCLUDE
    )
}

/// The file at [`PREPARE_SCRIPT`].
pub(crate) fn prepare_script_file() -> String {
    format!(
        "{}{}",
        header("Puts the cigen the install job built (the cigen-bin artifact) on PATH."),
        prepare_script()
    )
}

/// The file at [`INSTALL_SCRIPT`]: the same script for every job, pinned to `version`. Each step
/// passes the version it was generated for, and a file from another `cigen generate` (another
/// ref's checkout, or one left behind after an upgrade) fails it rather than install another
/// cigen.
pub(crate) fn install_script_file(version: &str) -> String {
    let header = header(&format!(
        "Installs cigen {version} from its release, checked against the release's checksum: sh install.sh {version}"
    ));
    let check = format!(
        "if [ \"${{1:-}}\" != '{version}' ]; then\n  echo \"$0 installs cigen {version}, but this step was generated for ${{1:-no version}}: run cigen generate and commit .github/\" >&2\n  exit 1\nfi\n"
    );
    format!("{header}{check}{}", release_script(version))
}

/// The install step for `version`.
pub(crate) fn install_release_step(version: &str, from: StepScripts) -> Mapping {
    let mut step = Mapping::new();
    step.insert(
        Value::String("name".into()),
        Value::String(format!("Install cigen {version}")),
    );
    let run = match from {
        StepScripts::Shared => run_shared(INSTALL_SCRIPT, version),
        StepScripts::Inline => Value::String(release_script(version)),
    };
    step.insert(Value::String("run".into()), run);
    step
}

/// Downloads the `cigen-bin` artifact the install job uploaded.
pub(crate) fn download_cigen_step() -> Mapping {
    let mut with = Mapping::new();
    with.insert(
        Value::String("name".into()),
        Value::String("cigen-bin".into()),
    );
    with.insert(
        Value::String("path".into()),
        Value::String(".cigen/bin".into()),
    );
    let mut step = Mapping::new();
    step.insert(
        Value::String("name".into()),
        Value::String("Download cigen binary".into()),
    );
    step.insert(
        Value::String("uses".into()),
        Value::String("actions/download-artifact@v4".into()),
    );
    step.insert(Value::String("with".into()), Value::Mapping(with));
    step
}

/// Makes the downloaded binaries executable and puts them on `PATH`, from `from`.
pub(crate) fn prepare_cigen_step(from: StepScripts) -> Mapping {
    let mut step = Mapping::new();
    step.insert(
        Value::String("name".into()),
        Value::String("Prepare cigen binary".into()),
    );
    let run = match from {
        StepScripts::Shared => run_shared(PREPARE_SCRIPT, ""),
        StepScripts::Inline => Value::String(prepare_script()),
    };
    step.insert(Value::String("run".into()), run);
    step
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_release_step_pins_the_version_and_checks_the_checksum() {
        let step = install_release_step("1.2.3", StepScripts::Inline);
        assert_eq!(
            step.get("name").and_then(Value::as_str),
            Some("Install cigen 1.2.3")
        );
        let script = step.get("run").and_then(Value::as_str).unwrap();
        assert!(script.contains("version=1.2.3\n"), "{script}");
        assert!(
            script.contains("\"$base/v$version/$asset.sha256\""),
            "{script}"
        );
        assert!(
            script.contains(
                "${CIGEN_RELEASE_URL:-https://github.com/DocSpring/cigen/releases/download}"
            ),
            "{script}"
        );
        // The shared file is the same script, under a header.
        let file = install_script_file("1.2.3");
        assert!(file.starts_with("# Generated by cigen"), "{file}");
        assert!(file.contains("Installs cigen 1.2.3"), "{file}");
        assert!(file.ends_with(script), "{file}");
        let shared = install_release_step("1.2.3", StepScripts::Shared);
        assert_eq!(
            shared.get("run").and_then(Value::as_str),
            Some("sh \"$GITHUB_WORKSPACE/.github/cigen/install.sh\" 1.2.3\n")
        );
    }

    /// A step generated for another version, or none, fails before it installs anything.
    #[test]
    fn the_shared_script_refuses_a_step_generated_for_another_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("install.sh");
        std::fs::write(&path, install_script_file("1.2.3")).unwrap();
        for args in [&["1.2.4"][..], &[]] {
            let output = std::process::Command::new("sh")
                .arg(&path)
                .args(args)
                .output()
                .unwrap();
            assert!(!output.status.success(), "{args:?}");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                stderr.contains("installs cigen 1.2.3, but this step was generated for"),
                "{stderr}"
            );
        }
    }

    fn job(image: &str, checkout: &[(&str, &str)]) -> cigen::plugin::protocol::JobDefinition {
        cigen::plugin::protocol::JobDefinition {
            image: image.into(),
            checkout: checkout
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
            ..Default::default()
        }
    }

    /// The shared script only where the checkout holds this commit's script at the workspace's
    /// root, with LF line endings.
    #[test]
    fn a_job_installs_from_the_shared_script_only_where_its_checkout_holds_it() {
        use crate::scripts::{
            StepScripts::{Inline, Shared as SharedScript},
            step_scripts as install_from,
        };
        for image in ["ubuntu-latest", "macos-15", "rust:latest"] {
            assert_eq!(install_from(&job(image, &[])), SharedScript, "{image}");
        }
        // Options that leave the files where they are.
        let keeps = job(
            "ubuntu-latest",
            &[
                ("fetch-depth", "0"),
                ("persist-credentials", "false"),
                ("lfs", "true"),
            ],
        );
        assert_eq!(install_from(&keeps), SharedScript);
        // CRLF on Windows, and a runner cigen can't resolve might be Windows.
        assert_eq!(install_from(&job("windows-latest", &[])), Inline);
        assert_eq!(install_from(&job("${{ matrix.os }}", &[])), Inline);
        // Another commit (a pull request's head), another repository, another directory, or a
        // checkout that may leave the file out.
        for key in ["ref", "repository", "path", "sparse-checkout", "filter"] {
            assert_eq!(
                install_from(&job("ubuntu-latest", &[(key, "x")])),
                Inline,
                "{key}"
            );
        }
    }
}
