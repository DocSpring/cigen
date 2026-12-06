//! An HTTP pass-record store on CircleCI (`pass_store: { url }`), in place of the CircleCI cache.
//!
//! - The setup job hashes the planned jobs as usual, then `cigen plan --circleci-continue
//!   --store-url` looks them all up in one batch, with the pipeline's V3 OIDC token, and counts
//!   the ones the store has as passed. No token (a fork build), a refusal, a timeout or any
//!   broken answer is a miss: every job runs.
//! - A planned job that passed (every container, for one with `parallelism`, each after its own
//!   toolchain check) writes its hash to `/tmp/cigen/gate/<job>/pass/<container>` and persists
//!   it, beside its gate marker. It holds no credential and records nothing itself, so a job with
//!   `parallelism` needs no recorder job.
//! - `cigen_gate` records each job whose containers all left the same hash, with its own token,
//!   before it checks the markers. A record that fails only warns: the gate's result is the
//!   check's.
//!
//! The store decides the scope from the token: only a pipeline of the default branch, under its
//! own config, writes trusted passes (DIRECTION.md, "Pass stores on CircleCI").
use crate::context::Store;
use crate::yaml::{run_step, single};
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

/// After the "Mark pass" checks in store mode: the container's hash, where the gate reads it.
pub(crate) fn pass_steps(job: &JobDefinition) -> (String, Vec<Value>) {
    let write = format!(
        "mkdir -p \"${{TMPDIR:-/tmp}}/cigen/gate/{0}/pass\"\ncp \"${{TMPDIR:-/tmp}}/cigen/hashes/{0}\" \"${{TMPDIR:-/tmp}}/cigen/gate/{0}/pass/${{CIRCLE_NODE_INDEX:-0}}\"\n",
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
pub(crate) fn record_step(store: &Store) -> Value {
    let command = format!(
        r#"set -eu
dir="${{TMPDIR:-/tmp}}/cigen/gate"
args=""
for entry in $CIGEN_GATE_JOBS; do
  job="${{entry%%:*}}"
  want=1
  case "$entry" in *:*) want="${{entry#*:}}" ;; esac
  pass="$dir/$job/pass"
  [ -d "$pass" ] || continue
  have=$(find "$pass" -maxdepth 1 -type f | wc -l | tr -d ' ')
  [ "$have" = "$want" ] || continue
  hashes=$(for file in "$pass"/*; do printf '%s\n' "$(cat "$file")"; done | sort -u)
  # Every container must have hashed the same inputs.
  [ "$(printf '%s\n' "$hashes" | wc -l | tr -d ' ')" = 1 ] || continue
  args="$args --job $job=$hashes"
done
if [ -z "$args" ]; then
  echo "No job to record."
  exit 0
fi
cigen record --store-url {url} --generation {generation}$args \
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
