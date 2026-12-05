//! The step that hashes a job's inputs with `cigen hash`, shared by the in-job skip flow and
//! planned jobs.
use crate::skip::Matrix;
use serde_yaml::{Mapping, Value};

/// `config_id` is the job's id in the config, which `cigen hash --job` takes (`build/test` for a
/// job generated as `test`). `config_flag` is what `cigen hash` needs to find the config (empty
/// for the default names). `modules_digest` is the digest of the job's module expansions when it
/// was generated, so the hash covers the steps this workflow runs even if a different cigen
/// computes it. `matrix` says which matrix entry, if any, the step passes to `cigen hash --matrix`
/// (GitHub's own entry, `toJSON(matrix)`, or a cigen `matrix:` instance's), so each entry gets its
/// own hash. `expect` is a GitHub expression for
/// the hash the planner computed, which `cigen hash --expect` compares with its own, and
/// `node_releases` one for the Node releases the planner resolved (`cigen hash --node-releases`),
/// so the job hashes and installs those.
///
/// The step writes `job_hash`, and the release each loose Node version resolved to, which the
/// `node` module's `setup-node` installs (`node_release_<digest>`).
pub(crate) fn compute_hash_step(
    config_id: &str,
    config_flag: &str,
    modules_digest: &str,
    matrix: &Matrix,
    expect: Option<&str>,
    node_releases: Option<&str>,
) -> Mapping {
    let digest_arg = if modules_digest.is_empty() {
        String::new()
    } else {
        format!("  --modules-digest {modules_digest} \\\n")
    };
    let matrix_arg = if *matrix != Matrix::None {
        "  --matrix \"$CIGEN_MATRIX\" \\\n"
    } else {
        ""
    };
    let expect_arg = if expect.is_some() {
        "  --expect \"$CIGEN_EXPECT\" \\\n"
    } else {
        ""
    };
    let releases_arg = if node_releases.is_some() {
        "  --node-releases \"$CIGEN_NODE_RELEASES\" \\\n"
    } else {
        ""
    };
    let script = format!(
        concat!(
            "set -euo pipefail\n",
            "mkdir -p .cigen/skip-cache\n",
            "mkdir -p .cigen/cache\n",
            "# Keep cigen's state out of `git status` and untracked-file checks.\n",
            "if exclude=\"$(git rev-parse --git-path info/exclude 2>/dev/null)\"; then\n",
            "  mkdir -p \"$(dirname \"$exclude\")\"\n",
            "  for state in .cigen/skip-cache/ .cigen/cache/ .cigen/bin/; do\n",
            "    grep -qxF \"$state\" \"$exclude\" 2>/dev/null || printf '%s\\n' \"$state\" >> \"$exclude\"\n",
            "  done\n",
            "fi\n",
            "cigen hash \\\n",
            "  --job {config_id}{config_flag} \\\n",
            "  --base-dir . \\\n",
            "{digest_arg}",
            "{matrix_arg}",
            "{expect_arg}",
            "{releases_arg}",
            "  --output job_hash \\\n",
            "  --cache .cigen/cache/file-hashes.json\n"
        ),
        config_id = config_id,
        config_flag = config_flag,
        digest_arg = digest_arg,
        matrix_arg = matrix_arg,
        expect_arg = expect_arg,
        releases_arg = releases_arg,
    );

    let mut step = Mapping::new();
    step.insert("name".into(), "Compute source hash".into());
    step.insert("id".into(), "compute_hash".into());
    step.insert("run".into(), Value::String(script));
    // Expressions go in environment variables, so the shell never parses their values.
    let mut env = Mapping::new();
    match matrix {
        Matrix::None => {}
        Matrix::Provider => {
            env.insert("CIGEN_MATRIX".into(), "${{ toJSON(matrix) }}".into());
        }
        Matrix::Entry(json) => {
            env.insert("CIGEN_MATRIX".into(), Value::String(json.clone()));
        }
    }
    if let Some(expect) = expect {
        env.insert("CIGEN_EXPECT".into(), expect.into());
    }
    if let Some(releases) = node_releases {
        env.insert("CIGEN_NODE_RELEASES".into(), releases.into());
    }
    if !env.is_empty() {
        step.insert("env".into(), Value::Mapping(env));
    }
    step
}
