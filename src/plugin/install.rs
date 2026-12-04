//! The script that downloads the cigen release that generated a config, checks it against the
//! release's checksum and puts it on `PATH`. Both providers use it, each with its own temporary
//! directory and its own way of adding to `PATH`. The checksum comes from the same release, so
//! it catches a corrupt download, not a replaced release (STATUS known problem 19).
//! `CIGEN_RELEASE_URL` points it at a mirror of the GitHub releases (same layout:
//! `<url>/v<version>/cigen-<target>.tar.gz` and its `.sha256`). On Windows it runs in Git Bash
//! (MSYS2 and Cygwin work too) and installs the `pc-windows-msvc` build.

/// The install script for `version`. `dir` is a shell expression for the directory to download
/// into; `add_to_path` is the last line, which puts `$dir/bin` on `PATH` for later steps.
pub fn release_script(version: &str, dir: &str, add_to_path: &str) -> String {
    format!(
        r#"set -eu
version={version}
base="${{CIGEN_RELEASE_URL:-https://github.com/DocSpring/cigen/releases/download}}"
system=$(uname -s)
case "$system" in
  Linux) os=unknown-linux-musl ;;
  Darwin) os=apple-darwin ;;
  MINGW32* | CLANG32*) echo "cigen has no release for 32-bit Windows ($system): use 64-bit Git Bash" >&2; exit 1 ;;
  # Git Bash (MINGW64), and MSYS2's other shells (UCRT64 is its default) and Cygwin.
  MINGW* | MSYS* | UCRT64* | CLANG64* | CLANGARM64* | CYGWIN*) os=pc-windows-msvc ;;
  *) echo "cigen has no release for $system" >&2; exit 1 ;;
esac
if [ "$os" = pc-windows-msvc ]; then
  # Git Bash runs emulated as x64 on Windows on Arm, so `uname -m` says x86_64 there; only
  # `uname -s` (MINGW64_NT-10.0-26200-ARM64) names the machine. MSYS2's CLANGARM64 is native Arm.
  case "$system" in
    *-ARM64 | CLANGARM64*) arch=aarch64 ;;
    *) arch=x86_64 ;;
  esac
else
  case "$(uname -m)" in
    x86_64 | amd64) arch=x86_64 ;;
    aarch64 | arm64) arch=aarch64 ;;
    *) echo "cigen has no release for $(uname -m)" >&2; exit 1 ;;
  esac
fi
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
# From stdin: given a path with `\` in it (RUNNER_TEMP is D:\a\_temp on Windows), sha256sum
# puts a `\` before the hash.
if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum < "$dir/$asset" | cut -d ' ' -f 1)
else
  actual=$(shasum -a 256 < "$dir/$asset" | cut -d ' ' -f 1)
fi
# A SHA-256 is 64 hex digits: an empty .sha256 must not match a sha tool that printed nothing.
if [ ${{#expected}} -ne 64 ] || [ "$actual" != "$expected" ]; then
  echo "cigen $version: $asset doesn't match its checksum (expected ${{expected:-nothing}}, got ${{actual:-nothing}})" >&2
  exit 1
fi
# From inside $dir: GNU tar (Git Bash's) reads an archive name with a `:` in it (D:\a\_temp\...) as
# a remote host.
(cd "$dir" && tar -xzf "$asset" -C bin)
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
