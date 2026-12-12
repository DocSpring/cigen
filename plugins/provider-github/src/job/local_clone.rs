//! `local_clone:`: on a self-hosted runner, a step before cigen's checkout updates a bare mirror
//! of the repository on the runner and points the workspace's `.git` at the mirror's objects
//! (`objects/info/alternates`), so `actions/checkout` fetches only what the mirror lacks. A step
//! after it fails the job unless the checkout is exactly the run's commit, with a clean tree.
//!
//! Prepare can only make a job slower or faster: `continue-on-error`, and every problem (no
//! `flock`, a lock held past the timeout, a failed fetch) leaves the checkout to fetch everything
//! itself. A mirror that lies can't pass a job either: git trusts stored objects without
//! re-hashing them, so when the workspace borrows objects, Verify re-hashes the commit and every
//! file and rebuilds the tree they make (about 3 s for the Linux kernel's 97,000 files on 12
//! cores). The scripts are written once, in the workflow's `env:`, never from the checkout,
//! which is what Verify checks. The setting isn't in any hash: the commit checked out is the same.

use cigen::plugin::protocol::{Diagnostic, JobDefinition, diagnostic};
use serde_yaml::{Mapping, Value};

/// The workflow-level variables that hold the scripts.
pub(crate) const PREPARE_VARIABLE: &str = "CIGEN_LOCAL_CLONE_PREPARE";
pub(crate) const VERIFY_VARIABLE: &str = "CIGEN_LOCAL_CLONE_VERIFY";

const PREPARE_RUN: &str = "eval \"$CIGEN_LOCAL_CLONE_PREPARE\"";
const VERIFY_RUN: &str = "eval \"$CIGEN_LOCAL_CLONE_VERIFY\"";

/// Where Prepare runs: a self-hosted Linux runner, for a run whose code is trusted.
/// `pull_request_target`, and any event about a pull request from a fork (`pull_request`,
/// `pull_request_review`, …), run code as the user that owns the mirror.
const PREPARE_CONDITION: &str = "runner.environment == 'self-hosted' && runner.os == 'Linux' && \
     github.event_name != 'pull_request_target' && (github.event.pull_request == null || \
     github.event.pull_request.head.repo.full_name == github.repository)";

/// Where Verify runs: every self-hosted Linux run, since a workspace keeps the link to the mirror
/// from an earlier job whatever this run's event. Prepare links a workspace only on Linux.
const VERIFY_CONDITION: &str = "runner.environment == 'self-hosted' && runner.os == 'Linux'";

/// Prepare, on one line. `s` gives up, leaving the checkout to fetch everything: Linux only
/// (macOS has no `flock`), and only where Verify's tools work. Every git command runs with no
/// hooks and no fsmonitor (`G`), so nothing planted in the mirror or the workspace runs beside the
/// token, which goes only to the fetches, through the environment. A link to a mirror that's gone
/// takes the workspace's `.git` with it, and an index that marks files git doesn't read
/// (skip-worktree in a job whose checkout isn't sparse, assume-unchanged) is removed. Under the lock the
/// mirror's config is written afresh, a `.lock` file inside it is a stopped fetch's, and each
/// fetch runs under `timeout`. A new workspace gets a `.git` whose `HEAD` is a commit from the
/// mirror, since `actions/checkout` wipes one it can't `reset --hard`.
pub(crate) const PREPARE: &str = concat!(
    r#"set +e +o pipefail; s() { echo "cigen local clone: $1, so the checkout fetches everything itself"; exit 0; }; "#,
    r#"G() { git -c core.hooksPath=/dev/null -c core.fsmonitor=false "$@"; }; "#,
    r#"k="AUTHORIZATION: basic $(printf 'x-access-token:%s' "$CIGEN_LOCAL_CLONE_TOKEN" | base64 | tr -d '\n')"; unset CIGEN_LOCAL_CLONE_TOKEN; "#,
    r#"[ "$RUNNER_OS" = Linux ] || s "it runs on Linux only"; "#,
    r#"for c in flock timeout split nproc sort comm; do command -v "$c" >/dev/null || s "this runner has no $c"; done; "#,
    r#"{ [ "$(printf 'a\0' | sed -z 's/a/b/' 2>/dev/null | tr -d '\0')" = b ] && printf 'a\0' | sort -z >/dev/null 2>&1 && comm -z /dev/null /dev/null >/dev/null 2>&1; } || s "this runner's sed, sort or comm has no -z"; "#,
    r#"r="$GITHUB_WORKSPACE${CIGEN_LOCAL_CLONE_PATH:+/$CIGEN_LOCAL_CLONE_PATH}"; g="$r/.git"; a="$g/objects/info/alternates"; "#,
    r#"if [ -f "$a" ]; then while IFS= read -r o; do [ -d "$o" ] || { echo "cigen local clone: $o is gone, so $g is removed"; rm -rf "$g"; break; }; done < "$a"; fi; "#,
    r#"if [ -f "$g/index" ]; then x='^[a-zS] '; [ "${CIGEN_LOCAL_CLONE_SPARSE-}" = true ] && x='^[a-z] '; "#,
    r#"G -C "$r" ls-files -v 2>/dev/null | grep -q "$x" && { echo "cigen local clone: $g/index marks files git doesn't read, so it's removed"; rm -f "$g/index"; }; fi; "#,
    r#"m="$CIGEN_LOCAL_CLONE/$GITHUB_REPOSITORY.git"; t="${CIGEN_LOCAL_CLONE_TIMEOUT:-300}"; u="$GITHUB_SERVER_URL/$GITHUB_REPOSITORY"; "#,
    r#"mkdir -p "${m%/*}" || s "it can't create ${m%/*}"; exec 9>"$m.lock" || s "it can't open $m.lock"; "#,
    r#"flock -w "$t" 9 || s "another job held the mirror for ${t}s"; "#,
    r#"if [ ! -d "$m/objects" ]; then rm -rf "$m"; G init -q --bare "$m" || s "it can't create $m"; fi; "#,
    r#"printf '[core]\n\trepositoryformatversion = 0\n\tbare = true\n[gc]\n\tauto = 0\n' > "$m/config" || s "it can't write $m/config"; "#,
    r#"find "$m" -name '*.lock' -type f -delete; "#,
    r#"f() { GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0="http.$u.extraheader" GIT_CONFIG_VALUE_0="$k" "#,
    r#"timeout "$t" git -c core.hooksPath=/dev/null -c core.fsmonitor=false -C "$m" -c protocol.version=2 fetch --quiet --no-tags "$@"; }; "#,
    r#"f --prune "$u" '+refs/heads/*:refs/heads/*' || echo "cigen local clone: the mirror's branches weren't updated (if this repeats, delete $m)"; "#,
    r#"f "$u" "+$CIGEN_LOCAL_CLONE_SHA:refs/cigen/last" || echo "cigen local clone: the mirror didn't get $CIGEN_LOCAL_CLONE_SHA"; "#,
    r#"exec 9>&-; o="$m/objects"; "#,
    r#"if [ -d "$g" ]; then { mkdir -p "${a%/*}" && { grep -qxF "$o" "$a" 2>/dev/null || echo "$o" >> "$a"; }; } || s "it can't write $a"; "#,
    r#"else h=$(G -C "$m" rev-parse -q --verify 'refs/cigen/last^{commit}' || G -C "$m" for-each-ref --count=1 --format='%(objectname)' refs/heads); "#,
    r#"[ -n "$h" ] || s "the mirror is empty"; "#,
    r#"{ mkdir -p "$r" && G init -q "$r" && echo "$o" > "$a" && G -C "$r" remote add origin "$u" && G -C "$r" update-ref --no-deref HEAD "$h"; } "#,
    r#"|| { rm -rf "$g"; s "it couldn't set up $g"; }; fi; "#,
    r#"echo "cigen local clone: $r borrows objects from $m""#,
);

/// Verify, on one line, with no hooks, fsmonitor or untracked cache. The checkout must be the
/// run's commit with nothing changed, and the index may not mark files git doesn't read. When the
/// workspace borrows objects, the commit is re-hashed, and every file and symlink is hashed fresh
/// from the work tree, in parallel, into indexes holding every entry of the checkout's (whose
/// entries decide line-ending conversion as they did for the checkout) without its stat data, so
/// git hashes each file rather than trusting its stat. A new index takes every entry, then the
/// changed ones over them, and the tree it writes must be the commit's. A copy of the checkout's index wouldn't do: its
/// cache-tree holds each folder's tree as read, lie and all, and `write-tree` would reuse it.
pub(crate) const VERIFY: &str = concat!(
    r#"set -e; export LC_ALL=C; G() { git -c core.hooksPath=/dev/null -c core.fsmonitor=false -c core.untrackedCache=false "$@"; }; "#,
    r#"r="$GITHUB_WORKSPACE${CIGEN_LOCAL_CLONE_PATH:+/$CIGEN_LOCAL_CLONE_PATH}"; cd "$r"; "#,
    r#"w=$CIGEN_LOCAL_CLONE_SHA; h=$(G rev-parse HEAD); "#,
    r#"[ "$h" = "$w" ] || { echo "::error::local clone: the checkout is at $h, not $w"; exit 1; }; "#,
    r#"[ -z "$(G status --porcelain --untracked-files=all)" ] || { echo "::error::local clone: the checkout has changes"; G status --short | head -20; exit 1; }; "#,
    r#"x='^[a-zS] '; [ "${CIGEN_LOCAL_CLONE_SPARSE-}" = true ] && x='^[a-z] '; "#,
    r#"[ -z "$(G ls-files -v | grep "$x" || true)" ] || { echo "::error::local clone: the index marks files git doesn't read (skip-worktree or assume-unchanged)"; exit 1; }; "#,
    r#"[ -s .git/objects/info/alternates ] || exit 0; "#,
    r#"[ "$(G cat-file commit HEAD | G hash-object -t commit --stdin)" = "$w" ] || { echo "::error::local clone: commit $w's object doesn't hash to its name"; exit 1; }; "#,
    r#"t=$(G cat-file commit HEAD | sed -n '1s/^tree //p'); d=$(mktemp -d "${RUNNER_TEMP:-/tmp}/cigen-verify.XXXXXX"); "#,
    r#"G ls-files -s -z | sort -z > "$d/before"; "#,
    r#"G ls-files -s -t -z | sed -z -n 's/^H 1\(00644\|00755\|20000\) [0-9a-f]* 0\t//p' > "$d/paths"; "#,
    r#"mkdir "$d/p"; split -n r/"$(nproc)" -t '\0' "$d/paths" "$d/p/"; "#,
    r#"for p in "$d"/p/*; do [ -s "$p" ] && { GIT_INDEX_FILE="$p.i" G update-index -z --index-info < "$d/before" && GIT_INDEX_FILE="$p.i" G update-index --add -z --stdin < "$p" && "#,
    r#"GIT_INDEX_FILE="$p.i" G ls-files -s -z | sort -z | comm -z -13 "$d/before" - > "$p.c" && touch "$p.ok"; } & done; wait; "#,
    r#"for p in "$d"/p/*; do case $p in *.i|*.ok|*.c) ;; *) [ ! -s "$p" ] || [ -f "$p.ok" ] || { echo "::error::local clone: the files couldn't be hashed"; exit 1; } ;; esac; done; "#,
    r#"{ cat "$d/before"; for c in "$d"/p/*.c; do [ ! -f "$c" ] || cat "$c"; done; } | GIT_INDEX_FILE="$d/index" G update-index -z --index-info; "#,
    r#"n=$(GIT_INDEX_FILE="$d/index" G write-tree); rm -rf "$d"; "#,
    r#"[ "$n" = "$t" ] || { echo "::error::local clone: the files checked out aren't commit $w's tree ($n, not $t)"; exit 1; }"#,
);

/// The env both steps share: the checkout's `path`, and the commit it must end at.
/// The variables both steps read. `CIGEN_LOCAL_CLONE_SPARSE` says the job's checkout is sparse,
/// so skip-worktree entries are expected: never git's own `core.sparseCheckout`, which an earlier
/// job can leave behind in a workspace to hide a file.
fn shared_env(job: &JobDefinition) -> Mapping {
    let mut env = Mapping::new();
    if let Some(path) = job.checkout.get("path") {
        env.insert("CIGEN_LOCAL_CLONE_PATH".into(), path.clone().into());
    }
    if job.checkout.contains_key("sparse-checkout") {
        env.insert("CIGEN_LOCAL_CLONE_SPARSE".into(), "true".into());
    }
    env.insert("CIGEN_LOCAL_CLONE_SHA".into(), "${{ github.sha }}".into());
    env
}

fn applies(job: &JobDefinition, job_map: &Mapping) -> bool {
    job.local_clone.is_some() && !job_map.contains_key("container")
}

/// The job's Prepare step, before the checkout, or None.
pub(super) fn prepare_step(job: &JobDefinition, job_map: &Mapping) -> Option<Mapping> {
    if !applies(job, job_map) {
        return None;
    }
    let clone = job.local_clone.as_ref()?;
    let mut env = Mapping::new();
    env.insert("CIGEN_LOCAL_CLONE".into(), clone.path.clone().into());
    env.insert(
        "CIGEN_LOCAL_CLONE_TIMEOUT".into(),
        clone.timeout.to_string().into(),
    );
    env.insert(
        "CIGEN_LOCAL_CLONE_TOKEN".into(),
        "${{ github.token }}".into(),
    );
    env.extend(shared_env(job));
    let mut step = Mapping::new();
    step.insert("name".into(), "Prepare local clone".into());
    step.insert("if".into(), PREPARE_CONDITION.into());
    step.insert("continue-on-error".into(), true.into());
    step.insert("shell".into(), "bash".into());
    step.insert("run".into(), PREPARE_RUN.into());
    step.insert("env".into(), Value::Mapping(env));
    Some(step)
}

/// The job's Verify step, right after the checkout, or None.
pub(super) fn verify_step(job: &JobDefinition, job_map: &Mapping) -> Option<Mapping> {
    if !applies(job, job_map) {
        return None;
    }
    let mut step = Mapping::new();
    step.insert("name".into(), "Verify checkout".into());
    step.insert("if".into(), VERIFY_CONDITION.into());
    step.insert("shell".into(), "bash".into());
    step.insert("run".into(), VERIFY_RUN.into());
    step.insert("env".into(), Value::Mapping(shared_env(job)));
    Some(step)
}

/// Whether a job's steps run the scripts, so the workflow's `env:` needs them.
pub(crate) fn runs_scripts(steps: &[Value]) -> bool {
    steps
        .iter()
        .any(|step| step.get("run").and_then(Value::as_str) == Some(PREPARE_RUN))
}

/// A warning for each job whose `local_clone` can't apply: a `container:` job, whose steps don't
/// see the runner's folders, or one on a GitHub-hosted runner, which keeps nothing between jobs.
pub(crate) fn warnings(
    workflow: &str,
    jobs: &[JobDefinition],
    rendered: &Mapping,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for job in jobs.iter().filter(|job| job.local_clone.is_some()) {
        let Some(job_map) = rendered.get(job.id.as_str()).and_then(Value::as_mapping) else {
            continue;
        };
        let reason = if job_map.contains_key("container") {
            "it runs in a `container:`, whose steps don't see the runner's folders"
        } else if job_map
            .get("runs-on")
            .and_then(Value::as_str)
            .is_some_and(|label| {
                ["ubuntu-", "windows-", "macos-"]
                    .iter()
                    .any(|p| label.starts_with(p))
            })
        {
            "it runs on a GitHub-hosted runner, which keeps nothing between jobs"
        } else {
            continue;
        };
        out.push(Diagnostic {
            level: diagnostic::Level::Warning as i32,
            code: "local_clone_unused".to_string(),
            title: format!("`{}` gets no local clone in workflow '{workflow}'", job.id),
            message: format!("job `{}` sets `local_clone`, but {reason}", job.id),
            fix_hint: "set `local_clone: false` on the job, or run it on a self-hosted runner"
                .to_string(),
            loc: None,
        });
    }
    out
}
