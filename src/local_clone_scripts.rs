//! `local_clone:`'s two scripts, which every provider runs: Prepare, before the checkout, updates
//! a bare mirror of the repository on the runner and points the workspace's `.git` at the mirror's
//! objects, and Verify, after it, fails the job unless the checkout is exactly the run's commit
//! with a clean tree. They're written for GitHub Actions. Another provider's are the same scripts
//! with the few fragments that name the host swapped for its own (`circleci_prepare`,
//! `circleci_verify`), so a fix to one reaches both.
//!
//! The mirror never loses an object a job may borrow: Prepare writes its config afresh under the
//! lock on every run, with `gc.auto = 0`, and nothing in cigen runs `git gc` or `prune` on it. A
//! fetch's `--prune` deletes a branch's ref, never its objects.

/// Prepare, on one line. `s` gives up, leaving the checkout to fetch everything: Linux only
/// (macOS has no `flock`), and only where Verify's tools work. Every git command runs with no
/// hooks and no fsmonitor (`G`), so nothing planted in the mirror or the workspace runs beside the
/// token, which goes only to the fetches, through the environment. A link to a mirror that's gone
/// takes the workspace's `.git` with it, and an index that marks files git doesn't read
/// (skip-worktree in a job whose checkout isn't sparse, assume-unchanged) is removed. Under the lock the
/// mirror's config is written afresh, a `.lock` file inside it is a stopped fetch's, and each
/// fetch runs under `timeout`. A new workspace gets a `.git` whose `HEAD` is a commit from the
/// mirror, since `actions/checkout` wipes one it can't `reset --hard`.
pub const GITHUB_PREPARE: &str = concat!(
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
pub const GITHUB_VERIFY: &str = concat!(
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

/// Each fragment of the GitHub scripts that names the host, and what CircleCI has in its place.
/// Each occurs exactly once in the script it's in (checked when the scripts are made, and by the
/// tests).
const CIRCLECI_PREPARE_SWAPS: [(&str, &str); 5] = [
    // GitHub's token goes to each fetch in a header. CircleCI fetches over SSH with the job's
    // checkout key, as its checkout does: the provider's SSH preparation, which every checkout
    // it generates runs (`CIGEN_LOCAL_CLONE_SSH`: the published host keys, the checkout key, and
    // `CIGEN_SSH` in batch mode), runs here first, and the hosts the checkout scans are scanned.
    // An unknown host or a missing key then fails the fetch at once rather than waiting at a
    // prompt until `timeout`. A pull request from a fork runs code
    // that isn't trusted, as the user that owns the mirror, so it never touches the mirror (on
    // GitHub, the step's `if:` decides that).
    (
        r#"k="AUTHORIZATION: basic $(printf 'x-access-token:%s' "$CIGEN_LOCAL_CLONE_TOKEN" | base64 | tr -d '\n')"; unset CIGEN_LOCAL_CLONE_TOKEN; "#,
        concat!(
            r#"[ -z "${CIRCLE_PR_REPONAME-}" ] || s "it's a pull request from a fork"; "#,
            r#"CIGEN_SSH="ssh -o BatchMode=yes -o StrictHostKeyChecking=yes"; eval "${CIGEN_LOCAL_CLONE_SSH-}"; "#,
            r#"for h in ${CIGEN_LOCAL_CLONE_KEYSCAN-}; do ssh-keyscan -H "$h" >> ~/.ssh/known_hosts 2>/dev/null; done; "#,
        ),
    ),
    (
        r#"[ "$RUNNER_OS" = Linux ] || s "it runs on Linux only"; "#,
        r#"[ "$(uname -s)" = Linux ] || s "it runs on Linux only"; "#,
    ),
    (GITHUB_WORKSPACE, CIRCLECI_WORKSPACE),
    (
        r#"m="$CIGEN_LOCAL_CLONE/$GITHUB_REPOSITORY.git"; t="${CIGEN_LOCAL_CLONE_TIMEOUT:-300}"; u="$GITHUB_SERVER_URL/$GITHUB_REPOSITORY"; "#,
        r#"m="$CIGEN_LOCAL_CLONE/$CIRCLE_PROJECT_USERNAME/$CIRCLE_PROJECT_REPONAME.git"; t="${CIGEN_LOCAL_CLONE_TIMEOUT:-300}"; u="$CIRCLE_REPOSITORY_URL"; "#,
    ),
    (
        r#"f() { GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0="http.$u.extraheader" GIT_CONFIG_VALUE_0="$k" "#,
        r#"f() { GIT_SSH_COMMAND="$CIGEN_SSH" "#,
    ),
];

/// The workspace: where the checkout puts the repository.
const GITHUB_WORKSPACE: &str =
    r#"r="$GITHUB_WORKSPACE${CIGEN_LOCAL_CLONE_PATH:+/$CIGEN_LOCAL_CLONE_PATH}"; "#;
const CIRCLECI_WORKSPACE: &str = r#"r="${CIRCLE_WORKING_DIRECTORY/#\~/$HOME}"; "#;

/// `script` with each `(from, to)` swapped, failing when a fragment isn't there exactly once.
fn swapped(script: &str, swaps: &[(&str, &str)]) -> String {
    let mut out = script.to_string();
    for (from, to) in swaps {
        assert_eq!(
            out.matches(from).count(),
            1,
            "the local clone script changed: `{from}` isn't in it once"
        );
        out = out.replace(from, to);
    }
    out
}

/// Prepare on CircleCI: GitHub's, fetching over SSH from `$CIRCLE_REPOSITORY_URL` into
/// `<folder>/<owner>/<repository>.git`, for the job's working directory.
pub fn circleci_prepare() -> String {
    swapped(GITHUB_PREPARE, &CIRCLECI_PREPARE_SWAPS)
}

/// Verify on CircleCI: GitHub's, for the job's working directory, with its errors as plain lines
/// (`ERROR: local clone: ...`) where GitHub has annotations.
pub fn circleci_verify() -> String {
    let annotations = GITHUB_VERIFY.matches("::error::").count();
    assert!(annotations > 0, "the local clone's Verify has no errors");
    swapped(GITHUB_VERIFY, &[(GITHUB_WORKSPACE, CIRCLECI_WORKSPACE)])
        .replace("::error::", "ERROR: ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circleci_scripts_are_githubs_with_the_host_swapped() {
        let prepare = circleci_prepare();
        let verify = circleci_verify();
        for script in [&prepare, &verify] {
            assert!(!script.contains("GITHUB_"), "{script}");
            assert!(!script.contains("::error::"), "{script}");
        }
        assert!(!prepare.contains("CIGEN_LOCAL_CLONE_TOKEN"), "{prepare}");
        assert!(
            prepare.contains(r#"u="$CIRCLE_REPOSITORY_URL""#),
            "{prepare}"
        );
        // The provider's SSH preparation, then batch mode for every fetch, even with none.
        let prepared = (prepare
            .find(r#"CIGEN_SSH="ssh -o BatchMode=yes -o StrictHostKeyChecking=yes"; eval "${CIGEN_LOCAL_CLONE_SSH-}"; "#))
        .unwrap();
        let fetch = prepare
            .find(r#"f() { GIT_SSH_COMMAND="$CIGEN_SSH" timeout"#)
            .unwrap();
        assert!(prepared < fetch, "{prepare}");
        assert!(
            verify.contains(
                r#"[ "$h" = "$w" ] || { echo "ERROR: local clone: the checkout is at $h, not $w""#
            ),
            "{verify}"
        );
    }
}
