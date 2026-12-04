//! Getting cigen onto the runner for the jobs that run it. By default a job downloads the cigen
//! release that generated the workflow (`cigen::plugin::install`). With
//! `cigen_install: { job: <id> }`, jobs take it from the `cigen-bin` artifact that job uploads
//! instead.
use serde_yaml::{Mapping, Value};

/// The install step for `version`. `CIGEN_RELEASE_URL` on the runner points it at a mirror of the
/// GitHub releases (same layout: `<url>/v<version>/cigen-<target>.tar.gz` and its `.sha256`).
pub(crate) fn install_release_step(version: &str) -> Mapping {
    let script = cigen::plugin::install::release_script(
        version,
        "${RUNNER_TEMP:-/tmp}/cigen",
        r#"echo "$dir/bin" >> "$GITHUB_PATH""#,
    );
    let mut step = Mapping::new();
    step.insert(
        Value::String("name".into()),
        Value::String(format!("Install cigen {version}")),
    );
    step.insert(Value::String("run".into()), Value::String(script));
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

/// Makes the downloaded binaries executable and puts them on `PATH`.
pub(crate) fn prepare_cigen_step() -> Mapping {
    let mut step = Mapping::new();
    step.insert(
        Value::String("name".into()),
        Value::String("Prepare cigen binary".into()),
    );
    step.insert(
        Value::String("run".into()),
        Value::String(
            "set -e\nchmod +x .cigen/bin/*\necho \"$PWD/.cigen/bin\" >> \"$GITHUB_PATH\"\n".into(),
        ),
    );
    step
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_release_step_pins_the_version_and_checks_the_checksum() {
        let step = install_release_step("1.2.3");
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
    }
}
