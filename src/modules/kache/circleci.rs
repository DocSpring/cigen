//! The kache module's CircleCI steps.
//!
//! On CircleCI, a run step downloads the release archive, checks it against the checksum the
//! module pins for its default version (or the release's own `.sha256` for another version), and
//! sets `RUSTC_WRAPPER` only once it checks out; anything else warns and leaves Cargo as it was. The
//! store is restored from `save_branch`'s newest save only. Every branch saves under a key of its
//! own, and every branch but `save_branch` empties the store first, so nothing it compiled is
//! ever restored. Branches are told apart in the shell (`$CIRCLE_BRANCH`), never with a pipeline
//! value, so the job can still be planned.
use super::Kache;
use super::expand::ENV;
use crate::modules::Expansion;
use crate::modules::steps::{restore_cache, run, save_cache};
use serde_yaml::Mapping;
use std::collections::BTreeMap;

/// Where the store lives on CircleCI, as `restore_cache` and `save_cache` name it.
const STORE: &str = "~/.cache/kache";

/// The step that stops kache at the end of the job, in the job's shell.
pub(super) const STOP: &str = "Stop kache";

/// The runners kache has a release for, as `uname -s`-`uname -m` patterns, and its target.
const TARGETS: &[(&str, &str)] = &[
    ("Linux-x86_64", "x86_64-unknown-linux-musl"),
    ("Linux-aarch64 | Linux-arm64", "aarch64-unknown-linux-musl"),
    ("Darwin-x86_64", "x86_64-apple-darwin"),
    ("Darwin-arm64", "aarch64-apple-darwin"),
];

/// The SHA-256 of each archive of the releases the module knows, computed from the archives
/// downloaded on 4 Dec 2026 (they match the release's `.sha256` files). The default version must
/// be here (a test checks).
pub(super) const CHECKSUMS: &[(&str, &[(&str, &str)])] = &[(
    "2.5.0",
    &[
        (
            "x86_64-unknown-linux-musl",
            "483ddab1e0453cdf2c28285383e4ca16551fcd58ac6faed88c112edc44d3dca3",
        ),
        (
            "aarch64-unknown-linux-musl",
            "c785a59884b10ce3d5f0468f697456effc70e2657bcad615933ddcbf508c65c0",
        ),
        (
            "x86_64-apple-darwin",
            "fbb1111b16fab93fd841717b0d0dbd0bdcab0f6bb3944edba613f51a81e0a928",
        ),
        (
            "aarch64-apple-darwin",
            "7dd1919c113afeb84a09aeb79de14f79b6ed60139da304872d2857a3fd92ed97",
        ),
    ],
)];

impl Kache {
    /// The branch whose store is restored: `main` unless set, since CircleCI has no value for
    /// the default branch. kache refuses `"*"`.
    fn branch(&self) -> &str {
        self.save_branch
            .circleci_branch()
            .expect("kache refuses `save_branch: \"*\"`")
    }

    pub(super) fn circleci(&self) -> Expansion {
        let prefix = format!("kache-v1-{{{{ arch }}}}-{}-{}-", self.job, self.version);
        Expansion {
            before: vec![
                restore_cache(
                    "Restore the kache store",
                    // `~` can't be in a branch name, so no other branch's key starts with this.
                    vec![format!("{prefix}{}~", self.branch())],
                ),
                run("Set up kache", self.install_script()),
            ],
            after: vec![
                run(STOP, self.stop_script()),
                save_cache(
                    "Save the kache store",
                    format!("{prefix}{{{{ .Branch }}}}~{{{{ .Revision }}}}"),
                    vec![STORE.to_string()],
                ),
            ],
            services: BTreeMap::new(),
            github_job: Mapping::new(),
        }
    }

    fn install_script(&self) -> String {
        let version = &self.version;
        let pinned = CHECKSUMS
            .iter()
            .find(|(release, _)| release == version)
            .map(|(_, checksums)| *checksums);
        let mut case = String::new();
        for (pattern, target) in TARGETS {
            let checksum = pinned
                .and_then(|checksums| checksums.iter().find(|(t, _)| t == target))
                .map(|(_, sha)| format!("; expected={sha}"))
                .unwrap_or_default();
            case.push_str(&format!("  {pattern}) target={target}{checksum} ;;\n"));
        }
        // The checksum the module pins proves the archive is the one it was written against; the
        // release's own `.sha256` only proves the download is complete.
        let expected = if pinned.is_some() {
            String::new()
        } else {
            "  curl -fsSL --retry 3 -o \"$dir/$archive.sha256\" \"$url.sha256\" || return 1\n  expected=$(cut -d ' ' -f 1 < \"$dir/$archive.sha256\")\n".to_string()
        };
        let remote = self.circleci_remote();
        format!(
            r#"echo 'export {ENV}' >> "$BASH_ENV"
echo 'export KACHE_CACHE_DIR="$HOME/.cache/kache"' >> "$BASH_ENV"
target=
expected=
case "$(uname -s)-$(uname -m)" in
{case}esac
install_kache() {{
  [ -n "$target" ] || {{ echo "kache has no release for $(uname -sm)"; return 1; }}
  dir=$(mktemp -d) || return 1
  archive="kache-$target.tar.gz"
  url="https://github.com/kunobi-ninja/kache/releases/download/v{version}/$archive"
  curl -fsSL --retry 3 -o "$dir/$archive" "$url" || return 1
{expected}  actual=$( (sha256sum "$dir/$archive" 2>/dev/null || shasum -a 256 "$dir/$archive") | cut -d ' ' -f 1)
  if [ -z "$expected" ] || [ "$expected" != "$actual" ]; then
    echo "kache's archive doesn't match its checksum"
    return 1
  fi
  tar -xzf "$dir/$archive" -C "$dir" kache kache-engine || return 1
  mkdir -p "$HOME/.local/bin" || return 1
  cp "$dir/kache" "$dir/kache-engine" "$HOME/.local/bin/"
}}
if install_kache; then
{remote}  echo 'export PATH="$HOME/.local/bin:$PATH"' >> "$BASH_ENV"
  echo 'export RUSTC_WRAPPER="$HOME/.local/bin/kache"' >> "$BASH_ENV"
else
  echo "kache's setup failed, so this job compiles without it" >&2
fi
"#
        )
    }

    /// With a remote, writes it to a config file of its own for `KACHE_CONFIG` (a daemon kache
    /// starts doesn't read `KACHE_S3_*`), outside the store so no cache saves it. Every branch
    /// but `save_branch` reads only (`remote_readonly`, and `KACHE_REMOTE_READONLY` for the
    /// wrapper). The keys stay in the job's environment (`KACHE_S3_ACCESS_KEY`,
    /// `KACHE_S3_SECRET_KEY`); the bucket's policy is what stops a branch writing with them.
    fn circleci_remote(&self) -> String {
        let Some(remote) = &self.remote else {
            return String::new();
        };
        // One quoted printf argument per line: every value passed `check_remote`, so none has a
        // quote, `%` or `\` in it, and CircleCI would read a heredoc's `<<` as a tag.
        let mut lines = vec![
            "[cache.remote]".to_string(),
            "type = \"s3\"".to_string(),
            format!("bucket = \"{}\"", remote.bucket),
            format!("region = \"{}\"", remote.region),
            format!("prefix = \"{}\"", remote.prefix),
        ];
        if let Some(endpoint) = &remote.endpoint {
            lines.push(format!("endpoint = \"{endpoint}\""));
        }
        let lines = lines
            .iter()
            .map(|line| format!("'{line}'"))
            .collect::<Vec<_>>()
            .join(" ");
        format!(
            r#"  config="$HOME/.config/cigen/kache.toml"
  mkdir -p "$HOME/.config/cigen"
  : > "$config"
  if [ "${{CIRCLE_BRANCH:-}}" != "{branch}" ]; then
    printf '[cache]\nremote_readonly = true\n\n' >> "$config"
    echo 'export KACHE_REMOTE_READONLY=1' >> "$BASH_ENV"
  fi
  printf '%s\n' {lines} >> "$config"
  echo "export KACHE_CONFIG=\"$config\"" >> "$BASH_ENV"
"#,
            branch = self.branch(),
        )
    }

    /// Stops the daemon so the store is complete, then empties it on any branch but
    /// `save_branch`, whose saves are the only ones restored.
    fn stop_script(&self) -> String {
        format!(
            r#"if [ -x "$HOME/.local/bin/kache" ]; then
  "$HOME/.local/bin/kache" daemon stop || true
fi
if [ "${{CIRCLE_BRANCH:-}}" != "{branch}" ]; then
  rm -rf "$HOME/.cache/kache"
  mkdir -p "$HOME/.cache/kache"
fi
"#,
            branch = self.branch()
        )
    }
}
