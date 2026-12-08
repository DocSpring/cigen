//! The Rust toolchains a job with `parallelism` installed, for its recorder to check. The
//! recorder hashes the job but doesn't run its steps, so each container, after its own steps
//! pass, copies rustup's `update-hashes` (the start of the checksum of each channel manifest it
//! installed from) into the workspace, under `<job>/toolchains/<container>/`, in the job's own
//! marker directory. A job id the provider gets is only letters, digits, `-` and `_`
//! (`orchestrator::job_names`), so no other job's markers are there, and the gate counts only
//! the files directly in `<job>/`, so these copies never count as markers. The recorder
//! runs `cigen check-toolchains` with each container's copy as its `RUSTUP_HOME`, and a
//! container that left none fails the check: the job records nothing and runs again next time.
use crate::yaml::{run_step, single};
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

/// Where the workspace is attached: the gate's markers are there too.
const WORKSPACE: &str = "/tmp/cigen/gate";

/// The containers' copies of a job's `update-hashes` as a script names them, `{job}` filled in;
/// each container's is `<this>/<CIRCLE_NODE_INDEX>/update-hashes`. `/tmp` as the gate's
/// markers have it, in the workspace's root.
pub(crate) const CONTAINERS_DIR: &str = "${MOCKCI_TMP:-/tmp}/cigen/gate/{job}/toolchains";

/// After a container's steps: its copy of `update-hashes`, persisted to the workspace.
pub(crate) fn persist_steps(job: &JobDefinition) -> Vec<Value> {
    let dir = CONTAINERS_DIR.replace("{job}", &job.id);
    let command = format!(
        "set -eu\ndir=\"{dir}/${{CIRCLE_NODE_INDEX:-0}}/update-hashes\"\nmkdir -p \"$dir\"\nsrc=\"${{RUSTUP_HOME:-$HOME/.rustup}}/update-hashes\"\nif [ -d \"$src\" ]; then\n  cp \"$src\"/* \"$dir\"/ 2>/dev/null || true\nfi\n"
    );
    let mut persist = Mapping::new();
    persist.insert("root".into(), WORKSPACE.into());
    persist.insert(
        "paths".into(),
        Value::Sequence(vec![format!("{}/toolchains", job.id).into()]),
    );
    vec![
        run_step("Keep the Rust toolchains for the recorder", &command, None),
        single("persist_to_workspace", Value::Mapping(persist)),
    ]
}

/// In the recorder, before it records: the workspace, with each container's copy.
pub(crate) fn attach_step() -> Value {
    let mut attach = Mapping::new();
    attach.insert("at".into(), WORKSPACE.into());
    single("attach_workspace", Value::Mapping(attach))
}
