//! An HTTP pass-record store on CircleCI (`pass_store: { url }`), in place of the CircleCI cache.
//!
//! - The setup job hashes the planned jobs as usual, then `cigen plan --circleci-continue
//!   --store-url` looks them all up in one batch, with the pipeline's V3 OIDC token, and counts
//!   the ones the store has as passed. No token (a fork build), a refusal, a timeout or any
//!   broken answer is a miss: every job runs.
//! - A planned job that passed (every container, for one with `parallelism`, each after its own
//!   toolchain check) writes its hash to
//!   `/tmp/cigen/gate/<job>/pass/<workflow id>/<container>` and persists it, beside its gate
//!   marker, unless its own token doesn't say `ssh-rerun: false` (a rerun with SSH, where anyone
//!   could have changed what ran). That stops an accidental record, not a deliberate one: someone in
//!   an SSH rerun can write the file themselves, as they could save to the cache. It records nothing
//!   itself, so a job with `parallelism` needs no recorder job.
//! - `cigen_gate` records each job whose containers all left the same hash in this workflow (a
//!   rerun from failed is a new workflow, and the workspace it inherits keeps the old one's files
//!   apart), with its own token, before it checks the markers. A file that isn't one hash is
//!   ignored. A record that fails only warns: the gate's result is the check's.
//!
//! Every job can get the token the gate records with (`circleci run oidc get`), so a job's own
//! code could record a pass, as it could save one in cache mode: only a pipeline of the default
//! branch, under its own config, writes trusted passes (DIRECTION.md, "Pass stores on CircleCI").
use crate::context::Store;
use crate::yaml::{run_step, single};
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

/// After the "Mark pass" checks in store mode: the container's hash, where the gate reads it.
pub(crate) fn pass_steps(job: &JobDefinition) -> (String, Vec<Value>) {
    let write = format!(
        r#"# The folder is persisted even when it stays empty: a job without a token records nothing.
mkdir -p "${{MOCKCI_TMP:-/tmp}}/cigen/gate/{0}/pass"
# Only a job whose own token says it's no rerun with SSH leaves its hash to record.
token=$(circleci run oidc get --v3 --aud cigen 2>/dev/null) || token=""
payload=$(printf '%s' "$token" | cut -d. -f2 | tr '_-' '/+')
case $(( ${{#payload}} % 4 )) in
  2) payload="$payload==" ;;
  3) payload="$payload=" ;;
esac
claims=$(printf '%s' "$payload" | base64 -d 2>/dev/null) || claims=""
if printf '%s' "$claims" | grep -Eq '"oidc\.circleci\.com/ssh-rerun" *: *false *[,}}]'; then
  pass="${{MOCKCI_TMP:-/tmp}}/cigen/gate/{0}/pass/$CIRCLE_WORKFLOW_ID"
  mkdir -p "$pass"
  cp "${{MOCKCI_TMP:-/tmp}}/cigen/hashes/{0}" "$pass/${{CIRCLE_NODE_INDEX:-0}}"
else
  echo "This job's token doesn't say it isn't a rerun with SSH, so its pass isn't recorded."
fi
"#,
        job.id
    );
    let mut persist = Mapping::new();
    persist.insert("root".into(), "/tmp/cigen/gate".into());
    persist.insert(
        "paths".into(),
        Value::Sequence(vec![format!("{}/pass", job.id).into()]),
    );
    (
        write,
        vec![single("persist_to_workspace", Value::Mapping(persist))],
    )
}

/// The gate's step that records the jobs that passed, before it checks the markers.
/// In a config with `tags`, a tag pipeline records nothing (`tag_pipelines.rs`); the gate's check
/// still runs.
pub(crate) fn record_step(store: &Store, tags: bool) -> Value {
    let tag = if tags {
        crate::tag_pipelines::stop_recording(false)
    } else {
        String::new()
    };
    let command = format!(
        r#"set -eu
{tag}dir="${{MOCKCI_TMP:-/tmp}}/cigen/gate"
set --
for entry in $CIGEN_GATE_JOBS; do
  job="${{entry%%:*}}"
  want=1
  case "$entry" in *:*) want="${{entry#*:}}" ;; esac
  # Only this workflow's files: a rerun inherits the workspace of the workflow it reruns.
  pass="$dir/$job/pass/$CIRCLE_WORKFLOW_ID"
  [ -d "$pass" ] || continue
  have=0
  for file in "$pass"/*; do
    if [ -f "$file" ]; then have=$((have + 1)); fi
  done
  [ "$have" = "$want" ] || continue
  hash=""
  for file in "$pass"/*; do
    this=$(cat "$file")
    # A hash is 64 lowercase hex digits; anything else is no pass.
    case "$this" in *[!0-9a-f]* | "") hash="" ; break ;; esac
    [ "${{#this}}" = 64 ] || {{ hash="" ; break ; }}
    # Every container must have hashed the same inputs.
    if [ -n "$hash" ] && [ "$hash" != "$this" ]; then hash="" ; break ; fi
    hash="$this"
  done
  [ -n "$hash" ] || continue
  set -- "$@" --job "$job=$hash"
done
if [ "$#" = 0 ]; then
  echo "No job to record."
  exit 0
fi
cigen record --store-url {url} --generation {generation} "$@" \
  || echo "WARNING: cigen record failed, so these passes weren't recorded"
"#,
        url = shell_quote(&store.url),
        generation = store.generation,
    );
    run_step("Record passes", &command, None)
}

/// `value` as one single-quoted shell word.
fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}
