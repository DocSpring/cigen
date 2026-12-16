//! The setup job's steps for `changed_from_main:` jobs (#836): `cigen baseline` works out each
//! job's keys, a push to `main` saves its baselines, and the lookups restore the baseline at the
//! branch's merge base with `main`. `cigen flags --baselines` then leaves out each job whose
//! baseline was found, and the marked jobs behind it.
//!
//! A baseline lives in CircleCI's cache under `cigen-baseline-v1-`, a key no pass lookup reads
//! (`passes::pass_key` starts `cigen-pass-`), so it can never skip a job as a pass would. The
//! saves come before the lookups: a branch's pipeline that restored a baseline must not save it
//! again under its own commit, which a fast-forward merge would put on `main`.
//!
//! With an HTTP `pass_store` (#837), the store holds them instead: `cigen baseline --store-url`
//! records and looks them up itself, and there are no cache steps.

use crate::options::ScheduledSignal;
use crate::yaml::{run_step, single};
use serde_yaml::{Mapping, Value};

/// Where `cigen baseline` writes, as the setup job's shell sees it.
pub(crate) const BASELINE_DIR: &str = "${MOCKCI_TMP:-/tmp}/cigen/baseline";
/// The same, as CircleCI's cache steps see it.
const CACHE_DIR: &str = "/tmp/cigen/baseline";

/// The key a baseline of `job` is saved and looked up under, from the file holding
/// `<commit>:<hash>`. The `:` ends it exactly, so no other job's key starts with it.
fn baseline_key(job: &str, file: &str) -> String {
    format!("cigen-baseline-v1-{job}-{{{{ checksum \"{CACHE_DIR}/{file}/{job}\" }}}}:")
}

/// The steps, for the marked jobs with inputs (`jobs`, by generated name).
pub(crate) fn steps(
    jobs: &[&str],
    scheduled: ScheduledSignal,
    store: Option<&crate::context::Store>,
) -> Vec<Value> {
    let mut command = format!(
        "set -eu\n{}{}",
        crate::heredoc::read_value("cigen_branch", "pipeline.git.branch"),
        crate::heredoc::read_value("cigen_tag", "pipeline.git.tag"),
    );
    command.push_str("set --\n");
    if let Some((read, test)) = scheduled.test() {
        command.push_str(&format!("{read}if {test}; then set -- --scheduled; fi\n"));
    }
    command.push_str(&format!(
        "out=\"{BASELINE_DIR}\"
rm -rf \"$out\"
cigen baseline --out \"$out\" --hash-dir \"${{MOCKCI_TMP:-/tmp}}/cigen/hashes\" --branch \"$cigen_branch\" --tag \"$cigen_tag\"{} \"$@\" {} || echo \"cigen baseline failed, so every changed_from_main job runs\"
mkdir -p \"$out/keys\" \"$out/save\" \"$out/record\"
",
        store
            .map(|store| format!(
                " --store-url '{}' --generation {}",
                store.url.replace('\'', "'\\''"),
                store.generation
            ))
            .unwrap_or_default(),
        jobs.join(" ")
    ));
    // Each key's file must exist for its `checksum`; a missing one is looked up where nothing is.
    for job in jobs {
        for file in ["keys", "save"] {
            command.push_str(&format!(
                "[ -s \"$out/{file}/{job}\" ] || echo \"none-$CIRCLE_BUILD_NUM\" > \"$out/{file}/{job}\"\n"
            ));
        }
    }
    let mut steps = vec![run_step("Find baselines", &command, None)];
    if store.is_some() {
        return steps;
    }
    for job in jobs {
        let mut save = Mapping::new();
        save.insert("name".into(), format!("Record baseline: {job}").into());
        save.insert("key".into(), baseline_key(job, "save").into());
        save.insert(
            "paths".into(),
            Value::Sequence(vec![format!("{CACHE_DIR}/record/{job}").into()]),
        );
        steps.push(single("save_cache", Value::Mapping(save)));
    }
    for job in jobs {
        let mut restore = Mapping::new();
        restore.insert("name".into(), format!("Look up baseline: {job}").into());
        restore.insert(
            "keys".into(),
            Value::Sequence(vec![baseline_key(job, "keys").into()]),
        );
        steps.push(single("restore_cache", Value::Mapping(restore)));
    }
    steps
}
