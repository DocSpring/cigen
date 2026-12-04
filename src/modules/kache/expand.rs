//! The steps the kache module adds.
//!
//! On GitHub, kache-action installs kache and keeps its store in the Actions cache. The step may
//! fail without failing the job, and when it does, the next step clears `RUSTC_WRAPPER`: the
//! action exports it as soon as kache is unpacked, before steps that can still fail.
//!
//! On CircleCI, a run step downloads the release archive and its checksum and sets
//! `RUSTC_WRAPPER` only once both check out; anything else warns and leaves Cargo as it was. The
//! store is restored from `save_branch`'s newest save only. Every branch saves under a key of its
//! own, and every branch but `save_branch` empties the store first, so nothing it compiled is
//! ever restored. Branches are told apart in the shell (`$CIRCLE_BRANCH`), never with a pipeline
//! value, so the job can still be planned.
use super::Kache;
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
                "${{{{ github.ref == 'refs/heads/{}' }}}}",
                self.save_branch
            )),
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
        let prefix = format!("kache-v1-{{{{ arch }}}}-{}-", self.version);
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
        format!(
            r#"echo 'export {ENV}' >> "$BASH_ENV"
echo 'export KACHE_CACHE_DIR="$HOME/.cache/kache"' >> "$BASH_ENV"
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) target=x86_64-unknown-linux-musl ;;
  Linux-aarch64 | Linux-arm64) target=aarch64-unknown-linux-musl ;;
  Darwin-x86_64) target=x86_64-apple-darwin ;;
  Darwin-arm64) target=aarch64-apple-darwin ;;
  *) target= ;;
esac
install_kache() {{
  [ -n "$target" ] || {{ echo "kache has no release for $(uname -sm)"; return 1; }}
  dir=$(mktemp -d) || return 1
  archive="kache-$target.tar.gz"
  url="https://github.com/kunobi-ninja/kache/releases/download/v{version}/$archive"
  curl -fsSL --retry 3 -o "$dir/$archive" "$url" || return 1
  curl -fsSL --retry 3 -o "$dir/$archive.sha256" "$url.sha256" || return 1
  expected=$(cut -d ' ' -f 1 < "$dir/$archive.sha256")
  actual=$( (sha256sum "$dir/$archive" 2>/dev/null || shasum -a 256 "$dir/$archive") | cut -d ' ' -f 1)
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
