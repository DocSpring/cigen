//! `planner: { runs_on: … }`: the runner the planner and the gate share. The planner must be
//! Linux. Each job hashes itself again and records its pass under its own hash, so a planner
//! that sees more files than the job, or different bytes, only makes it run. But a planner
//! that sees fewer can skip a job whose inputs changed: on macOS's case-insensitive filesystem
//! two paths that differ only in case check out as one file. So a label that names Windows or
//! macOS anywhere is refused, and so is a runner an expression picks, which can't be checked at
//! all. A label can't prove the OS (`self-hosted`, a larger runner's own name), so the planner
//! also refuses to plan skips on a runner that isn't Linux or whose workspace folds case
//! (`cigen plan --github-hashes`).

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::{CigenConfig, PlannerCheckout, PlannerConfig, SkipMode};

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    let github = config.providers.iter().any(|provider| provider == "github");
    let circleci = config
        .providers
        .iter()
        .any(|provider| provider == "circleci");
    if config.act.is_some() && !github {
        errors.push(
            ConfigError::new(
                ErrorCode::UnusedAct,
                "`act:` changes only GitHub Actions workflows, and this config generates none",
            )
            .at(&["act"])
            .suggest("Remove `act:`, or add `github` to `provider`."),
        );
    }
    if let Some(planner) = &config.planner {
        errors.extend(check_labels(planner, &["planner", "runs_on"]));
        if planner.gate_name.is_some() {
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidGateName,
                    "`gate_name` names one workflow's gate, so it goes in that workflow's `planner:`",
                )
                .at(&["planner", "gate_name"])
                .suggest("Move `gate_name` into the `planner:` of the workflow whose gate it names: two gates under one name would report one check."),
            );
        }
        // Used by a planned workflow that leaves out a key the top level sets: each key comes
        // from the workflow's own `planner:` first (#577).
        let planned = config.workflows.values().any(|workflow| {
            workflow.skip_mode() == SkipMode::Planner
                && workflow.planner.as_ref().is_none_or(|own| {
                    (planner.runs_on.is_some() && own.runs_on.is_none())
                        || (planner.checkout.is_some() && own.checkout.is_none())
                })
        });
        // On CircleCI the setup job plans every workflow, and takes only `checkout` from the
        // top-level `planner:`: its image is `circleci: { setup_options }`'s.
        let circleci_sparse = circleci && planner.checkout == Some(PlannerCheckout::Sparse);
        if !(planned && github) && !circleci_sparse {
            errors.push(
                ConfigError::new(ErrorCode::UnusedPlanner, "no workflow uses the top-level `planner:`")
                    .at(&["planner"])
                    .suggest("GitHub Actions workflows with `skip: planner` use it, for each key their own `planner:` leaves out, and on CircleCI the setup job uses its `checkout: sparse`: set `skip: planner` on a workflow, set `checkout: sparse`, or remove the top-level `planner:` (or the keys every workflow sets itself)."),
            );
        }
        if circleci && !github && planner.runs_on.is_some() {
            errors.push(
                ConfigError::new(
                    ErrorCode::UnusedPlanner,
                    "`planner: { runs_on }` names a GitHub Actions runner, and this config generates only CircleCI",
                )
                .at(&["planner", "runs_on"])
                .suggest("Set the setup job's image with `circleci: { setup_options: { image, resource_class } }`, and remove `runs_on`."),
            );
        }
    }
    let top_checkout = config
        .planner
        .as_ref()
        .and_then(|planner| planner.checkout)
        .unwrap_or_default();
    for (name, workflow) in &config.workflows {
        let Some(planner) = &workflow.planner else {
            continue;
        };
        errors.extend(check_labels(
            planner,
            &["workflows", name, "planner", "runs_on"],
        ));
        if circleci && !github {
            errors.push(
                ConfigError::new(
                    ErrorCode::UnusedPlanner,
                    format!("workflow `{name}` sets `planner:`, but on CircleCI one setup job plans every workflow"),
                )
                .at(&["workflows", name, "planner"])
                .suggest("Move `checkout: sparse` to a top-level `planner:`, and remove the workflow's `planner:`."),
            );
        } else if circleci && planner.checkout.is_some_and(|own| own != top_checkout) {
            // One setup job plans every workflow on CircleCI, from the top-level `planner:`'s
            // checkout; a workflow's own would apply on GitHub only, and read as if it applied
            // to both.
            errors.push(
                ConfigError::new(
                    ErrorCode::UnusedPlanner,
                    format!("workflow `{name}` sets its planner's `checkout:`, but CircleCI's setup job plans every workflow from the top-level `planner:`'s"),
                )
                .at(&["workflows", name, "planner", "checkout"])
                .suggest("Set `checkout:` in the top-level `planner:` only, so both providers check out the same way."),
            );
        } else if workflow.skip_mode() != SkipMode::Planner {
            errors.push(
                ConfigError::new(
                    ErrorCode::UnusedPlanner,
                    format!("workflow `{name}` sets `planner:` but has no planner"),
                )
                .at(&["workflows", name, "planner"])
                .suggest(format!(
                    "Set `skip: planner` on workflow `{name}`, or remove its `planner:`."
                )),
            );
        }
    }
    errors.extend(super::gate_name::check(config));
    errors
}

/// The first label the planner can't run on, as one error at `at`.
fn check_labels(planner: &PlannerConfig, at: &[&str]) -> Option<ConfigError> {
    planner.runs_on.as_ref()?.0.iter().find_map(|label| {
        let label = label.trim();
        let (message, fix) = if label.contains("${{") {
            (
                format!("`{label}` is an expression: cigen can't tell which runner it picks, so it can't check the planner can hash there"),
                "Name the runner's label itself (`ubuntu-24.04-arm`, a larger or self-hosted runner's labels).",
            )
        } else if label.contains([':', '/']) {
            (
                format!("`{label}` looks like a container image, not a runner label: the planner runs on the runner itself"),
                "Name a runner label (`ubuntu-latest`, a larger or self-hosted runner's labels).",
            )
        } else if os_family(label) == Some("Windows") {
            (
                format!("`{label}` is a Windows runner: the planner's scripts are bash, and a Windows checkout's CRLF text would hash differently from the jobs'"),
                "Run the planner on a Linux runner: the jobs it plans may still run on Windows.",
            )
        } else if os_family(label) == Some("macOS") {
            (
                format!("`{label}` is a macOS runner: its case-insensitive filesystem checks two paths that differ only in case out as one file, so the planner could see fewer files than a job and skip it when one changed"),
                "Run the planner on a Linux runner: the jobs it plans may still run on macOS.",
            )
        } else {
            return None;
        };
        Some(
            ConfigError::new(ErrorCode::InvalidPlannerRunner, message)
                .at(at)
                .suggest(fix),
        )
    })
}

/// The OS a label names anywhere in it, when it isn't Linux: `windows-latest`, `self-hosted-macos`,
/// `mac-mini`, `osx-arm64`, `darwin`. A word is split at any character that isn't a letter or a
/// digit, so `machine-1` names nothing.
fn os_family(label: &str) -> Option<&'static str> {
    let label = label.to_ascii_lowercase();
    let word = |names: &[&str]| {
        label
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| names.contains(&word))
    };
    if label.contains("windows") || word(&["win", "win32", "win64"]) {
        Some("Windows")
    } else if label.contains("macos") || label.contains("darwin") || word(&["mac", "osx"]) {
        Some("macOS")
    } else {
        None
    }
}

impl CigenConfig {
    /// Workflow `name`'s `planner:` key `key`: its own `planner:`'s, else the top-level one's.
    fn planner_key<T>(&self, name: &str, key: impl Fn(&PlannerConfig) -> Option<T>) -> Option<T> {
        self.workflows
            .get(name)
            .and_then(|workflow| workflow.planner.as_ref())
            .and_then(&key)
            .or_else(|| self.planner.as_ref().and_then(&key))
    }

    /// The runner labels of workflow `name`'s planner and gate: its own `planner: { runs_on }`,
    /// else the top-level one, else `ubuntu-latest`.
    pub fn planner_runs_on(&self, name: &str) -> Vec<String> {
        self.planner_key(name, |planner| planner.runs_on.clone())
            .map_or_else(
                || vec![crate::schema::DEFAULT_PLANNER_RUNNER.to_string()],
                |labels| labels.0,
            )
    }

    /// Whether workflow `name`'s planner checks out sparse (`planner: { checkout: sparse }`): its
    /// own `planner:`'s `checkout`, else the top-level one's.
    pub fn planner_sparse_checkout(&self, name: &str) -> bool {
        self.planner_key(name, |planner| planner.checkout)
            == Some(crate::schema::PlannerCheckout::Sparse)
    }

    /// The name workflow `name`'s gate reports its check under (`planner: { gate_name }`), only
    /// ever the workflow's own; `None` for the gate's job id.
    pub fn planner_gate_name(&self, name: &str) -> Option<String> {
        self.workflows
            .get(name)?
            .planner
            .as_ref()?
            .gate_name
            .clone()
    }
}
