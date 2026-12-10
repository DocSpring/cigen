#!/bin/sh
# Installs cigen (https://github.com/DocSpring/cigen) from a GitHub release.
#
#   curl -fsSL https://cigen.dev/install.sh | sh
#   curl -fsSL https://cigen.dev/install.sh | sh -s -- 0.2.1
#
# The argument, or CIGEN_VERSION, picks a version; without one it installs the latest release.
# CIGEN_INSTALL_DIR is where the binaries go (default: ~/.local/bin). CIGEN_DOWNLOAD_URL replaces
# the release's download URL, for a mirror or a local test: the assets are read from
# $CIGEN_DOWNLOAD_URL/<asset>, and file:// URLs work with curl.
#
# It installs cigen, its provider plugins (cigen-provider-github, cigen-provider-circleci) and its
# `.star` evaluator (cigen-starlark) side by side, after checking the archive against its published
# SHA-256. On Windows it runs under Git Bash (or MSYS2 or Cygwin) and installs the .exe files.

set -eu

repo="DocSpring/cigen"

fail() {
  echo "cigen install: $*" >&2
  exit 1
}

version="${1:-${CIGEN_VERSION:-latest}}"
version="${version#v}"
install_dir="${CIGEN_INSTALL_DIR:-${HOME}/.local/bin}"

exe=""
case "$(uname -s)" in
  Linux) os="unknown-linux-musl" ;;
  Darwin) os="apple-darwin" ;;
  MINGW32* | CLANG32*) fail "no build for 32-bit Windows ($(uname -s)). Use 64-bit Git Bash, or build from source: cargo install --git https://github.com/${repo} cigen" ;;
  MINGW* | MSYS* | UCRT64* | CLANG64* | CLANGARM64* | CYGWIN*)
    # Git Bash (MINGW64), MSYS2's shells (UCRT64 is its default) or Cygwin on Windows.
    os="pc-windows-msvc"
    exe=".exe"
    ;;
  *) fail "no build for $(uname -s). Build from source: cargo install --git https://github.com/${repo} cigen" ;;
esac
if [ -n "$exe" ]; then
  # On Arm, Git Bash runs emulated as x64: `uname -m` says x86_64 there, and only `uname -s`
  # (MINGW64_NT-10.0-26200-ARM64) names the machine. MSYS2's CLANGARM64 is native Arm.
  case "$(uname -s)" in
    *-ARM64 | CLANGARM64*) arch="aarch64" ;;
    *) arch="x86_64" ;;
  esac
else
  case "$(uname -m)" in
    x86_64 | amd64) arch="x86_64" ;;
    aarch64 | arm64) arch="aarch64" ;;
    *) fail "no build for $(uname -m). Build from source: cargo install --git https://github.com/${repo} cigen" ;;
  esac
fi
asset="cigen-${arch}-${os}.tar.gz"

if [ -n "${CIGEN_DOWNLOAD_URL:-}" ]; then
  base="${CIGEN_DOWNLOAD_URL%/}"
elif [ "$version" = "latest" ]; then
  base="https://github.com/${repo}/releases/latest/download"
else
  base="https://github.com/${repo}/releases/download/v${version}"
fi

download() {
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$1" -o "$2"
  elif command -v wget >/dev/null 2>&1; then
    wget -q "$1" -O "$2"
  else
    fail "needs curl or wget to download cigen"
  fi
}

# Reads the file from stdin: given a path with `\` in it (a Windows temp directory), sha256sum
# puts a `\` before the hash.
sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum <"$1" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 <"$1" | awk '{print $1}'
  else
    fail "needs sha256sum or shasum to verify the download"
  fi
}

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

echo "Downloading ${base}/${asset}"
download "${base}/${asset}" "${tmp}/${asset}" ||
  fail "couldn't download ${base}/${asset}. Check the version at https://github.com/${repo}/releases"
download "${base}/${asset}.sha256" "${tmp}/${asset}.sha256" ||
  fail "couldn't download ${base}/${asset}.sha256, so the archive can't be verified"

expected="$(awk '{print $1}' "${tmp}/${asset}.sha256")"
actual="$(sha256 "${tmp}/${asset}")"
if [ -z "$expected" ] || [ "$expected" != "$actual" ]; then
  fail "${asset} doesn't match its checksum (expected ${expected:-nothing}, got ${actual}). Nothing was installed."
fi

mkdir -p "${tmp}/unpacked"
# From inside the directory: tar reads `\` in a path (a Windows TMPDIR) as an escape, and GNU tar
# reads a `:` (D:\...) as a remote host.
(cd "${tmp}/unpacked" && tar -xzf "../${asset}")
binaries="cigen${exe} cigen-provider-github${exe} cigen-provider-circleci${exe}"
for bin in $binaries; do
  [ -f "${tmp}/unpacked/${bin}" ] || fail "${asset} has no ${bin}. Nothing was installed."
done
# The evaluator of `.star` config files. Releases up to 0.4.0 have none; every later one ships it,
# so one that lacks it is broken. The version is the archive's own cigen's, which also covers
# `latest`.
if [ -f "${tmp}/unpacked/cigen-starlark${exe}" ]; then
  binaries="${binaries} cigen-starlark${exe}"
else
  shipped="$("${tmp}/unpacked/cigen${exe}" --version 2>/dev/null | awk '{print $2}')"
  newest="$(printf '%s\n0.4.0\n' "${shipped:-0.4.0}" | sort -t. -k1,1n -k2,2n -k3,3n | tail -n 1)"
  if [ "$newest" != "0.4.0" ]; then
    fail "${asset} has no cigen-starlark${exe}, which cigen ${shipped} ships with. Nothing was installed."
  fi
fi
mkdir -p "$install_dir"
for bin in $binaries; do
  # Copy beside the target and rename, so a running cigen is never half overwritten.
  cp "${tmp}/unpacked/${bin}" "${install_dir}/.${bin}.new"
  chmod 755 "${install_dir}/.${bin}.new"
  mv -f "${install_dir}/.${bin}.new" "${install_dir}/${bin}"
done

echo "Installed $("${install_dir}/cigen${exe}" --version) to ${install_dir}"
# Git Bash's PATH holds /d/a/x, not D:\a\x.
path_dir="$install_dir"
if command -v cygpath >/dev/null 2>&1; then
  path_dir="$(cygpath -u "$install_dir")"
fi
case ":${PATH}:" in
  *":${path_dir}:"*) ;;
  *) echo "${path_dir} isn't on your PATH. Add it: export PATH=\"${path_dir}:\$PATH\"" ;;
esac
