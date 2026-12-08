//! Round 3 of the review of #401: spellings that still passed the new positive readers, each run
//! end to end in mockci. Each job reaches a committed file no command names; the second commit
//! breaks it and touches no declared input, so the job must run again and fail. CI's runners
//! have no npm, node or rsync, so stand-ins do what each probe needs of them; git is the real one.

mod support;

use support::breaking::{breaking_reruns_with, reruns};

/// `npm test` runs `node -e 1`; npm passes its `node-options` setting to node as NODE_OPTIONS.
const PACKAGE: (&str, &str) = (
    "package.json",
    r#"{"name":"x","version":"1.0.0","scripts":{"test":"node -e 1"}}"#,
);
/// The module `--require ./tools` loads: a directory, so no word names the file.
const INDEX: (&str, &str) = ("tools/index.js", "console.error('loaded');\n");
const INDEX_BROKEN: &str = "process.exit(1);\n";

/// A stand-in `npm`: its `node-options` setting from `--node-options` (abbreviated too),
/// `npm_config_node_options`, a `--userconfig` file or an earlier `config set` (spelled `c`, or
/// any prefix from `co`, as npm takes it), passed to `node -e 1` for `test`.
const NPM: &str = r#"#!/bin/sh
case $1 in
  c|co*)
    case "config" in "$1"*|c) ;; *) exit 1 ;; esac
    if [ "$2" = set ]; then echo "${3#node-options=}" > .npm-stand-in-config; fi
    exit 0 ;;
esac
options=${npm_config_node_options:-}
[ -f .npm-stand-in-config ] && options=$(cat .npm-stand-in-config)
test=
for arg in "$@"; do
  case $arg in
    --node-opt*=*) options=${arg#*=} ;;
    --userconfig=*) options=$(sed -n 's/^node-options=//p' "${arg#*=}") ;;
    test) test=1 ;;
  esac
done
[ -n "$test" ] && NODE_OPTIONS=$options exec node -e 1
"#;

/// A stand-in `node`: `--require DIR` in NODE_OPTIONS loads `DIR/index.js`, which fails when it
/// calls `process.exit(1)` and otherwise prints `loaded`.
const NODE: &str = r#"#!/bin/sh
case ${NODE_OPTIONS:-} in
  *--require\ *)
    dir=${NODE_OPTIONS#*--require }
    dir=${dir%% *}
    if grep -q 'process.exit(1)' "$dir/index.js"; then exit 1; fi
    echo loaded >&2 ;;
esac
"#;

/// A stand-in `rsync`: it splits `-e`'s remote shell honouring quotes, as rsync does, and runs
/// the ProxyCommand ssh would.
const RSYNC: &str = r#"#!/bin/sh
while [ $# -gt 0 ]; do
  if [ "$1" = -e ]; then shell=$2; shift; fi
  shift
done
eval "set -- $shell"
for word in "$@"; do
  case $word in -oProxyCommand=*) sh -c "${word#-oProxyCommand=}" ;; esac
done
"#;

fn npm_reruns(command: &str, extra: &[(&str, &str)]) {
    let mut files = vec![PACKAGE, INDEX];
    files.extend_from_slice(extra);
    breaking_reruns_with(
        command,
        &files,
        "tools/index.js",
        INDEX_BROKEN,
        &[("npm", NPM), ("node", NODE)],
    );
}

// Control: round 2 refuses the full spelling.
#[test]
fn control_npm_node_options() {
    npm_reruns("npm --node-options='--require ./tools' test", &[]);
}

// npm takes a long option abbreviated: `--node-opt` is `--node-options`.
#[test]
fn npm_node_options_abbreviated() {
    npm_reruns("npm --node-opt='--require ./tools' test", &[]);
}

// npm reads every setting from `npm_config_*`.
#[test]
fn npm_node_options_from_environment() {
    npm_reruns("npm_config_node_options='--require ./tools' npm test", &[]);
}

// `--userconfig` names a file of settings.
#[test]
fn npm_userconfig_option() {
    npm_reruns(
        "npm --userconfig=./tools/npmrc test",
        &[("tools/npmrc", "node-options=--require ./tools\n")],
    );
}

// npm takes a unique prefix of a command's name: `conf` is `config`.
#[test]
fn npm_config_set_abbreviated() {
    npm_reruns(
        "npm conf set node-options='--require ./tools'\nnpm test",
        &[],
    );
}

// rsync splits `-e` honouring quotes, so ssh gets one `-oProxyCommand=…` word after the host.
// (GitHub's default `bash -e` has no pipefail, so the step's status is grep's.)
#[test]
fn rsync_remote_shell_quoted_option() {
    breaking_reruns_with(
        "rsync -a -e \"ssh -o BatchMode=yes h.invalid '-oProxyCommand=node tools'\" src/ h2.invalid:dst 2>&1 | grep -q loaded",
        &[INDEX],
        "tools/index.js",
        INDEX_BROKEN,
        &[("rsync", RSYNC), ("node", NODE_REQUIRE_ARGUMENT)],
    );
}

/// A stand-in `node` for `node DIR`: it loads `DIR/index.js`, as [`NODE`] does for `--require`.
const NODE_REQUIRE_ARGUMENT: &str = r#"#!/bin/sh
if grep -q 'process.exit(1)' "$1/index.js"; then exit 1; fi
echo loaded >&2
"#;

// git's ext:: transport runs its URL as a command once GIT_ALLOW_PROTOCOL allows it.
#[test]
fn git_ext_transport() {
    reruns(
        "GIT_ALLOW_PROTOCOL=ext git ls-remote \"ext::sh -c sh% tools/che''ck.sh>&2&&git-upload-pack% .\" >/dev/null",
    );
}
