//! The step that hashes a job's inputs with `cigen hash`, shared by the in-job skip flow and
//! planned jobs.
use crate::skip::Matrix;
use serde_yaml::{Mapping, Value};

/// Where the hash step writes the job's own Rust channels and the manifests it hashed
/// (`cigen hash --toolchains`), which `cigen check-toolchains` reads before the job records.
/// In the runner's temporary directory, not the checkout, so a step that cleans the checkout
/// (`git clean -xdf`) doesn't remove it.
pub(crate) const TOOLCHAINS_FILE: &str = "\"${RUNNER_TEMP:-/tmp}/cigen-toolchains.json\"";

/// What the hash step passes `cigen hash`.
pub(crate) struct HashStep<'a> {
    /// The job's id in the config, which `cigen hash --job` takes (`build/test` for a job
    /// generated as `test`)
    pub config_id: &'a str,
    /// What `cigen hash` needs to find the config (empty for the default names), and the project
    /// when it isn't CI's root (`cigen_flags`: ` --base-dir <dir>`)
    pub config_flag: &'a str,
    /// The digest of the job's module expansions when it was generated, so the hash covers the
    /// steps this workflow runs even if a different cigen computes it. A job with modules also
    /// writes its Rust channels for `cigen check-toolchains` (`TOOLCHAINS_FILE`).
    pub modules_digest: &'a str,
    /// The job's definition digest when it was generated, so `cigen hash` can tell a config
    /// that changed since (#671)
    pub definition_digest: &'a str,
    /// Which matrix entry, if any, the step passes to `cigen hash --matrix` (GitHub's own entry,
    /// `toJSON(matrix)`, or a cigen `matrix:` instance's), so each entry gets its own hash
    pub matrix: &'a Matrix,
    /// A GitHub expression for the hash the planner computed, which `cigen hash --expect`
    /// compares with its own
    pub expect: Option<&'a str>,
    /// One for the Node releases the planner resolved (`cigen hash --node-releases`), so the
    /// job hashes and installs those
    pub node_releases: Option<&'a str>,
    /// One for the manifests the planner resolved Rust channels to (`CIGEN_RUST_CHANNELS`), so
    /// the job hashes those without fetching them
    pub rust_channels: Option<&'a str>,
    /// What the workflow's jobs that state `runner_platform` resolve their `runs-on` to
    /// (`cigen hash --runs-on`)
    pub runs_on: &'a crate::runs_on::RunsOn,
    /// One for the commits the planner resolved action refs to (`CIGEN_ACTION_REFS`), so the
    /// job hashes those without asking a server
    pub action_refs: Option<&'a str>,
    /// One for what the plan's runs of the command inputs printed (`CIGEN_COMMAND_OUTPUTS`), so
    /// the job hashes those without running the commands
    pub command_outputs: Option<&'a str>,
    /// The job has command inputs with `name:`: the step gives them to the later steps through
    /// `$GITHUB_ENV` (`cigen hash --export-env github`)
    pub export_env: bool,
    /// For an entry of a planned GitHub matrix: also write the job's unit hash (`unit_hash`),
    /// which the gate records, and compare `expect` with that rather than the entry's hash
    pub unit: bool,
}

/// The output a planned GitHub matrix's hash step writes its unit hash to.
pub(crate) const UNIT_OUTPUT: &str = "unit_hash";

impl HashStep<'_> {
    /// The step. It writes `job_hash`, and the release each loose Node version resolved to,
    /// which the `node` module's `setup-node` installs (`node_release_<digest>`).
    pub(crate) fn render(&self) -> Mapping {
        let (words, env) = self.parts();
        let args: String = words.iter().map(|word| format!("  {word} \\\n")).collect();
        let script = format!(
            concat!(
                "set -eu\n",
                "mkdir -p {state_dir}\n",
                "cigen hash \\\n",
                "{args}",
                "  --output job_hash \\\n",
                "  --cache {file_hashes}\n"
            ),
            state_dir = crate::state_paths::STATE_DIR_SH,
            file_hashes = crate::state_paths::FILE_HASHES_SH,
            args = args,
        );

        let mut step = Mapping::new();
        step.insert("name".into(), "Compute source hash".into());
        step.insert("id".into(), "compute_hash".into());
        step.insert("run".into(), Value::String(script));
        if !env.is_empty() {
            step.insert("env".into(), Value::Mapping(env));
        }
        step
    }

    /// The step's `cigen hash` arguments before `--output`, as shell words on one line, and the
    /// variables they read: what a `skip-start` step passes its hash step (`skip/actions.rs`).
    pub(crate) fn words(&self) -> (String, Mapping) {
        let (words, env) = self.parts();
        (words.join(" "), env)
    }

    /// The arguments, each flag with its value, and the step's environment.
    fn parts(&self) -> (Vec<String>, Mapping) {
        let mut args = vec![format!("--job {}{}", self.config_id, self.config_flag)];
        // The project is CI's root unless the flags name another one.
        if !self.config_flag.contains(" --base-dir ") {
            args.push("--base-dir .".to_string());
        }
        if !self.modules_digest.is_empty() {
            args.push(format!("--modules-digest {}", self.modules_digest));
        }
        if !self.definition_digest.is_empty() {
            args.push(format!("--definition-digest {}", self.definition_digest));
        }
        if *self.matrix != Matrix::None {
            args.push("--matrix \"$CIGEN_MATRIX\"".to_string());
        }
        if self.unit {
            args.push(format!("--unit-output {UNIT_OUTPUT}"));
        }
        if self.expect.is_some() {
            let flag = if self.unit {
                "--expect-unit"
            } else {
                "--expect"
            };
            args.push(format!("{flag} \"$CIGEN_EXPECT\""));
        }
        if self.node_releases.is_some() {
            args.push("--node-releases \"$CIGEN_NODE_RELEASES\"".to_string());
        }
        if self.export_env {
            args.push("--export-env github".to_string());
        }
        // What `cigen check-toolchains` reads before the job records: its Rust channels, and
        // any action ref its plan handed it that moved since.
        if !self.modules_digest.is_empty() || self.action_refs.is_some() {
            args.push(format!("--toolchains {TOOLCHAINS_FILE}"));
        }
        let mut runs_on_args = Vec::new();
        let mut runs_on_env = Mapping::new();
        self.runs_on.pass(&mut runs_on_args, &mut runs_on_env);
        args.extend(runs_on_args);

        // Expressions go in environment variables, so the shell never parses their values.
        let mut env = Mapping::new();
        match self.matrix {
            Matrix::None => {}
            Matrix::Provider => {
                env.insert("CIGEN_MATRIX".into(), "${{ toJSON(matrix) }}".into());
            }
            Matrix::Entry(json) => {
                env.insert("CIGEN_MATRIX".into(), Value::String(json.clone()));
            }
        }
        if let Some(expect) = self.expect {
            env.insert("CIGEN_EXPECT".into(), expect.into());
        }
        if let Some(releases) = self.node_releases {
            env.insert("CIGEN_NODE_RELEASES".into(), releases.into());
        }
        if let Some(channels) = self.rust_channels {
            env.insert("CIGEN_RUST_CHANNELS".into(), channels.into());
        }
        env.extend(runs_on_env);
        if let Some(refs) = self.action_refs {
            env.insert("CIGEN_ACTION_REFS".into(), refs.into());
        }
        if let Some(outputs) = self.command_outputs {
            env.insert("CIGEN_COMMAND_OUTPUTS".into(), outputs.into());
        }
        (args, env)
    }
}

/// The command that checks the job's Rust toolchains are the ones its hash covered, for a job
/// with modules (`cigen check-toolchains`): a shell condition, true when the job may record. The
/// step needs the job's hash in `JOB_HASH` (`JOB_HASH_ENV`), which the file must hold.
pub(crate) fn toolchains_checked() -> String {
    format!("cigen check-toolchains {TOOLCHAINS_FILE} --hash \"${{JOB_HASH:-}}\"")
}

/// `JOB_HASH`'s value in a step after the hash step: the hash it computed.
pub(crate) const JOB_HASH_ENV: &str = "${{ steps.compute_hash.outputs.job_hash }}";
