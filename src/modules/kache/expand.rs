//! The steps the kache module adds.
//!
//! On GitHub, kache-action installs kache and keeps its store in the Actions cache. The step may
//! fail without failing the job, and when it does, the next step clears `RUSTC_WRAPPER`: the
//! action exports it as soon as kache is unpacked, before steps that can still fail.
//!
//! Only `save_branch` saves, and on GitHub only under a trigger that runs its own ref's code
//! (`cigen::github_events`): `pull_request_target`, `issue_comment` and `workflow_run` run on the
//! default branch's ref but can build a pull request's code. Each job's store has a key of its
//! own (the job's name is in it), because a cache key is written once.
//!
//! On CircleCI, a run step downloads the release archive, checks it against the checksum the
//! module pins for its default version (or the release's own `.sha256` for another version), and
//! sets `RUSTC_WRAPPER` only once it checks out; anything else warns and leaves Cargo as it was. The
//! store is restored from `save_branch`'s newest save only. Every branch saves under a key of its
//! own, and every branch but `save_branch` empties the store first, so nothing it compiled is
//! ever restored. Branches are told apart in the shell (`$CIRCLE_BRANCH`), never with a pipeline
//! value, so the job can still be planned.
use super::Kache;
use crate::github_events::recording_event;
use crate::modules::Expansion;
use crate::modules::steps::{restore_cache, run, save_cache, uses};
use crate::schema::Step;
use serde_yaml::Value;
use std::collections::BTreeMap;

/// `kunobi-ninja/kache-action` v1.
const ACTION: &str = "kunobi-ninja/kache-action@061011817fd04b0e460f79d6bb3c115b1fc8f029";
const STEP_ID: &str = "kache";
/// Where the store lives on CircleCI, as `restore_cache` and `save_cache` name it.
const STORE: &str = "~/.cache/kache";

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

/// A store kept with a `target/` from an earlier run (the rust module caches it) needs kache's
/// adaptive incremental mode off, or it neither stores nor uploads the crates that changed.
const ENV: &str = "KACHE_ADAPTIVE_INCREMENTAL=0";

impl Kache {
    pub(super) fn github(&self) -> Expansion {
        let mut with = BTreeMap::new();
        with.insert("version".to_string(), Value::from(self.version.clone()));
        with.insert("github-cache".to_string(), Value::from("true"));
        with.insert(
            "save-cache".to_string(),
            Value::from(format!(
                "${{{{ github.ref == 'refs/heads/{}' && {} }}}}",
                self.save_branch,
                recording_event()
            )),
        );
        with.insert(
            "cache-key-prefix".to_string(),
            Value::from(format!("kache-{}", self.job)),
        );
        with.insert("pr-comment".to_string(), Value::from("false"));
        let mut setup = uses("Set up kache", ACTION, with);
        if let Step::Uses(step) = &mut setup {
            step.extra.insert("id".to_string(), Value::from(STEP_ID));
            step.extra
                .insert("continue-on-error".to_string(), Value::from(true));
        }
        let mut fallback = run(
            "Compile without kache",
            "echo \"::warning::kache's setup failed, so this job compiles without it\"\necho \"RUSTC_WRAPPER=\" >> \"$GITHUB_ENV\"\n",
        );
        if let Step::Run(step) = &mut fallback {
            step.condition = Some(format!("steps.{STEP_ID}.outcome == 'failure'"));
        }
        Expansion {
            before: vec![
                run(
                    "Configure kache",
                    format!("echo \"{ENV}\" >> \"$GITHUB_ENV\"\n"),
                ),
                setup,
                fallback,
            ],
            after: Vec::new(),
            services: BTreeMap::new(),
        }
    }

    pub(super) fn circleci(&self) -> Expansion {
        let prefix = format!("kache-v1-{{{{ arch }}}}-{}-{}-", self.job, self.version);
        Expansion {
            before: vec![
                restore_cache(
                    "Restore the kache store",
                    // `~` can't be in a branch name, so no other branch's key starts with this.
                    vec![format!("{prefix}{}~", self.save_branch)],
                ),
                run("Set up kache", self.install_script()),
            ],
            after: vec![
                run("Stop kache", self.stop_script()),
                save_cache(
                    "Save the kache store",
                    format!("{prefix}{{{{ .Branch }}}}~{{{{ .Revision }}}}"),
                    vec![STORE.to_string()],
                ),
            ],
            services: BTreeMap::new(),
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
  echo 'export PATH="$HOME/.local/bin:$PATH"' >> "$BASH_ENV"
  echo 'export RUSTC_WRAPPER="$HOME/.local/bin/kache"' >> "$BASH_ENV"
else
  echo "kache's setup failed, so this job compiles without it" >&2
fi
"#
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
            branch = self.save_branch
        )
    }
}
