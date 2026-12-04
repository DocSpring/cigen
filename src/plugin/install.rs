//! The script that downloads the cigen release that generated a config, checks it against the
//! release's checksum and puts it on `PATH`. Both providers use it, each with its own temporary
//! directory and its own way of adding to `PATH`. The checksum comes from the same release, so
//! it catches a corrupt download, not a replaced release (STATUS known problem 19).
//! `CIGEN_RELEASE_URL` points it at a mirror of the GitHub releases (same layout:
//! `<url>/v<version>/cigen-<target>.tar.gz` and its `.sha256`).

/// The install script for `version`. `dir` is a shell expression for the directory to download
/// into; `add_to_path` is the last line, which puts `$dir/bin` on `PATH` for later steps.
pub fn release_script(version: &str, dir: &str, add_to_path: &str) -> String {
    format!(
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
dir="{dir}"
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
{add_to_path}
"#
    )
}

/// Whether the version the core sent can name a release.
pub fn is_release_version(version: &str) -> bool {
    !version.is_empty()
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
}
