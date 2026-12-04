//! Getting cigen onto the runner for the jobs that run it. By default a job downloads the cigen
//! release that generated the workflow, checks it against the release's checksum and puts it on
//! `PATH`. The checksum comes from the same release, so it catches a corrupt download, not a
//! replaced release (STATUS known problem 19). With `cigen_install: { job: <id> }`, jobs take it
//! from the `cigen-bin` artifact that job uploads instead.
use serde_yaml::{Mapping, Value};

/// The install step for `version`. `CIGEN_RELEASE_URL` on the runner points it at a mirror of the
/// GitHub releases (same layout: `<url>/v<version>/cigen-<target>.tar.gz` and its `.sha256`).
pub(crate) fn install_release_step(version: &str) -> Mapping {
    let script = format!(
        r#"set -eu
version={version}
base="${{CIGEN_RELEASE_URL:-https://github.com/DocSpring/cigen/releases/download}}"
case "$(uname -s)" in
  Linux) os=unknown-linux-musl ;;
  Darwin) os=apple-darwin ;;
  *) echo "cigen has no release for $(uname -s)" >&2; exit 1 ;;
esac
case "$(uname -m)" in
  x86_64 | amd64) arch=x86_64 ;;
  aarch64 | arm64) arch=aarch64 ;;
  *) echo "cigen has no release for $(uname -m)" >&2; exit 1 ;;
esac
asset="cigen-$arch-$os.tar.gz"
dir="${{RUNNER_TEMP:-/tmp}}/cigen"
mkdir -p "$dir/bin"
fetch() {{
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --retry 3 "$1" -o "$2"
  else
    wget -q "$1" -O "$2"
  fi
}}
fetch "$base/v$version/$asset" "$dir/$asset"
fetch "$base/v$version/$asset.sha256" "$dir/$asset.sha256"
expected=$(cut -d ' ' -f 1 "$dir/$asset.sha256")
if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$dir/$asset" | cut -d ' ' -f 1)
else
  actual=$(shasum -a 256 "$dir/$asset" | cut -d ' ' -f 1)
fi
if [ "$actual" != "$expected" ]; then
  echo "cigen $version: $asset doesn't match its checksum (expected $expected, got $actual)" >&2
  exit 1
fi
tar -xzf "$dir/$asset" -C "$dir/bin"
echo "$dir/bin" >> "$GITHUB_PATH"
"#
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
