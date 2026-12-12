//! `runner_speedups:`: one step, first thing in a job, that sets the machine up for speed on a
//! GitHub-hosted Linux runner, before cigen's checkout so the checkout gains too. The ideas are
//! from lockyer-labs/github-actions-hacks (MIT). The settings only change how fast the job runs,
//! never what it does, so they aren't inputs: the step isn't in the job's hash.
//!
//! The script is written once, in the workflow's `env:` ([`VARIABLE`]), and each job's step
//! runs it: about 150 bytes a job rather than 600. The step's `if:` holds it to GitHub's own
//! runners (`runner.environment` is `self-hosted` on others), the script to Linux, and
//! `continue-on-error` means a setting that fails never fails the job. A job in a `container:`
//! gets none: its steps run in the container, without the host's `sudo` or Docker.
//!
//! In a job with a skip check, the Docker restart moves into a step of its own after the check
//! ([`split`]), held to a run that didn't find its pass, so a job that skips never pays for it
//! (0.5 s on x64, 2.5–3 s on arm64). The rest stays before the checkout: `git` must precede it.

use anyhow::{Result, bail};
use cigen::plugin::protocol::{Diagnostic, JobDefinition, diagnostic};
use serde_yaml::{Mapping, Value};

/// The workflow-level variable that holds the script, written once for every job that runs it.
pub(crate) const VARIABLE: &str = "CIGEN_SPEEDUPS";

/// Where the step runs: GitHub's own machines. The script leaves macOS and Windows alone.
const CONDITION: &str = "runner.environment == 'github-hosted'";

/// Each job's step runs the script from [`VARIABLE`].
pub(crate) const RUN: &str = "eval \"$CIGEN_SPEEDUPS\"";

/// The script, on one line: GitHub prints the workflow's `env:` in each step's log, so it costs
/// one line there. GitHub runs `bash -e`, so it starts with `set +e`: a setting that fails leaves
/// the rest to run. `CIGEN_SPEEDUPS_OFF` lists the speedups a job turned off;
/// `CIGEN_SPEEDUPS_DOCKER` asks for the Docker restart, `metacopy` or a RAM disk's size. The RAM
/// disk's `data-root` joins Docker's `daemon.json`, which a runner may not have.
/// `apt-get update` skips translations, package list diffs, AppStream metadata and the
/// `command-not-found` index, none of which a CI job reads.
pub(crate) const SCRIPT: &str = concat!(
    r#"set +e; [ "$RUNNER_OS" = Linux ] || exit 0; o=" ${CIGEN_SPEEDUPS_OFF-} "; "#,
    r#"case $o in *" nodiscard "*) ;; *) sudo mount -o remount,nodiscard / ;; esac; "#,
    r#"case $o in *" git "*) ;; *) sudo git config --system checkout.workers 0 ;; esac; "#,
    r#"case $o in *" apt "*) ;; *) echo 'Acquire{Languages "none";PDiffs "false";IndexTargets::deb{"#,
    r#"DEP-11::DefaultEnabled "false";DEP-11-icons::DefaultEnabled "false";"#,
    r#"DEP-11-icons-small::DefaultEnabled "false";DEP-11-icons-hidpi::DefaultEnabled "false";"#,
    r#"CNF::DefaultEnabled "false";};};' | sudo tee /etc/apt/apt.conf.d/99cigen >/dev/null ;; esac; "#,
    r#"d=${CIGEN_SPEEDUPS_DOCKER-}; [ -n "$d" ] || exit 0; "#,
    r#"sudo systemctl stop docker.socket docker containerd; "#,
    r#"sudo modprobe overlay && echo Y | sudo tee /sys/module/overlay/parameters/metacopy >/dev/null; "#,
    r#"if [ "$d" != metacopy ]; then sudo mkdir -p /mnt/docker-ram /etc/docker && "#,
    r#"sudo mount -t tmpfs -o "size=$d,mode=0711" tmpfs /mnt/docker-ram && "#,
    r#"{ sudo cat /etc/docker/daemon.json 2>/dev/null || echo '{}'; } | "#,
    r#"jq '. + {"data-root": "/mnt/docker-ram"}' > "$RUNNER_TEMP/daemon.json" && "#,
    r#"sudo cp "$RUNNER_TEMP/daemon.json" /etc/docker/daemon.json; fi; "#,
    r#"sudo systemctl start containerd docker"#,
);

/// The names of the speedups other than Docker's, as `CIGEN_SPEEDUPS_OFF` lists them.
const ALL_BUT_DOCKER: &str = "nodiscard git apt";

/// The name of a job's Docker step, when the restart runs after the skip check.
pub(crate) const DOCKER_STEP: &str = "Speed up Docker";

/// Splits a job's speedups `step` for a job whose steps run only when `runs` (its skip check's
/// condition) holds: the step without the Docker restart, for before the checkout (None when
/// nothing is left in it), and a step that only restarts Docker, under `runs` too (None when
/// the job gets no restart). With no skip check, the step stays whole.
pub(super) fn split(step: Mapping, runs: Option<&str>) -> (Option<Mapping>, Option<Mapping>) {
    let Some(runs) = runs else {
        return (Some(step), None);
    };
    let mut early = step;
    let Some(Value::Mapping(env)) = early.get_mut("env") else {
        return (Some(early), None);
    };
    let Some(size) = env.remove("CIGEN_SPEEDUPS_DOCKER") else {
        return (Some(early), None);
    };
    let off = env.get("CIGEN_SPEEDUPS_OFF").and_then(Value::as_str);
    let nothing_left = off == Some(ALL_BUT_DOCKER);
    if env.is_empty() {
        early.remove("env");
    }
    let mut docker_env = Mapping::new();
    docker_env.insert("CIGEN_SPEEDUPS_OFF".into(), ALL_BUT_DOCKER.into());
    docker_env.insert("CIGEN_SPEEDUPS_DOCKER".into(), size);
    let mut docker = early.clone();
    docker.insert("name".into(), DOCKER_STEP.into());
    docker.insert("if".into(), format!("{CONDITION} && ({runs})").into());
    docker.insert("env".into(), Value::Mapping(docker_env));
    ((!nothing_left).then_some(early), Some(docker))
}

/// The job's speedups step, or None when it gets none.
pub(super) fn step(
    job: &JobDefinition,
    job_map: &Mapping,
    running: &[Mapping],
) -> Result<Option<Mapping>> {
    let Some(speedups) = &job.runner_speedups else {
        return Ok(None);
    };
    if job_map.contains_key("container") || !may_be_linux(job_map) {
        return Ok(None);
    }
    let docker = speedups.docker
        && !job_map.contains_key("services")
        && (speedups.docker_own || uses_docker(running));
    let off: Vec<&str> = [
        ("nodiscard", speedups.nodiscard),
        ("git", speedups.git),
        ("apt", speedups.apt),
    ]
    .into_iter()
    .filter_map(|(name, on)| (!on).then_some(name))
    .collect();
    if off.len() == 3 && !docker {
        return Ok(None);
    }
    let mut env = Mapping::new();
    if !off.is_empty() {
        env.insert("CIGEN_SPEEDUPS_OFF".into(), off.join(" ").into());
    }
    if docker {
        let size = &speedups.docker_ram_disk;
        if !size.is_empty() && !cigen::schema::is_tmpfs_size(size) {
            bail!(
                "`runner_speedups: {{ docker_ram_disk: {size} }}` isn't a tmpfs size: write a number with \
                 k, m or g after it (`8g`), or a percentage of memory (`50%`)"
            );
        }
        let value = if size.is_empty() { "metacopy" } else { size };
        env.insert("CIGEN_SPEEDUPS_DOCKER".into(), value.into());
    }
    let mut step = Mapping::new();
    step.insert("name".into(), "Speed up the runner".into());
    step.insert("if".into(), CONDITION.into());
    step.insert("continue-on-error".into(), true.into());
    step.insert("shell".into(), "bash".into());
    step.insert("run".into(), RUN.into());
    if !env.is_empty() {
        step.insert("env".into(), Value::Mapping(env));
    }
    Ok(Some(step))
}

/// A warning for each job whose own setting asks for Docker (`docker: true`, `docker_ram_disk`)
/// that gets no Docker restart, with the reason: its `services:` (a restart stops them), a
/// `container:`, a runner that isn't Linux, or a level below it that turned Docker off.
pub(crate) fn warnings(
    workflow: &str,
    jobs: &[JobDefinition],
    rendered: &Mapping,
) -> Vec<Diagnostic> {
    let mut warnings = Vec::new();
    for job in jobs {
        let Some(speedups) = job.runner_speedups.as_ref().filter(|s| s.docker_own) else {
            continue;
        };
        let Some(Value::Mapping(job_map)) = rendered.get(job.id.as_str()) else {
            continue;
        };
        let restarted = job_map
            .get("steps")
            .and_then(Value::as_sequence)
            .is_some_and(|steps| {
                steps.iter().any(|step| {
                    step.get("env")
                        .is_some_and(|env| env.get("CIGEN_SPEEDUPS_DOCKER").is_some())
                })
            });
        if restarted {
            continue;
        }
        let reason = if job_map.contains_key("container") {
            "it runs in a `container:`, which gets no speedups"
        } else if !may_be_linux(job_map) {
            "its runner isn't Linux"
        } else if job_map.contains_key("services") {
            "it has `services:`, and restarting Docker would stop them"
        } else if !speedups.docker {
            "`docker: false` turns the restart off"
        } else {
            continue;
        };
        warnings.push(Diagnostic {
            level: diagnostic::Level::Warning as i32,
            code: "runner_speedups_docker".to_string(),
            title: format!("`{}` gets no Docker restart in workflow '{workflow}'", job.id),
            message: format!(
                "job `{}` asks for Docker's speedups (`runner_speedups: {{ docker: true }}` or `docker_ram_disk`), but {reason}",
                job.id
            ),
            fix_hint: "remove `docker` and `docker_ram_disk` from the job's `runner_speedups`".to_string(),
            loc: None,
        });
    }
    warnings
}

/// Whether `steps` (a job's) run the script, so the workflow must hold it.
pub(crate) fn runs_script(steps: &[Value]) -> bool {
    steps
        .iter()
        .any(|step| step.get("run").and_then(Value::as_str) == Some(RUN))
}

/// Whether the job's runner may be Linux: not when every label names macOS or Windows.
fn may_be_linux(job_map: &Mapping) -> bool {
    let labels: Vec<&str> = match job_map.get("runs-on") {
        Some(Value::String(label)) => vec![label.as_str()],
        Some(Value::Sequence(labels)) => labels.iter().filter_map(Value::as_str).collect(),
        _ => return true,
    };
    labels.is_empty()
        || !labels.iter().all(|label| {
            let label = label.to_ascii_lowercase();
            label.starts_with("macos") || label.starts_with("windows")
        })
}

/// Whether one of the job's steps uses Docker: a `run:` that names `docker` (`docker build`,
/// `docker compose`, `docker-compose`) or a `docker/` action.
fn uses_docker(running: &[Mapping]) -> bool {
    running.iter().any(|step| {
        let run = step.get("run").and_then(Value::as_str).unwrap_or_default();
        let uses = step.get("uses").and_then(Value::as_str).unwrap_or_default();
        uses.starts_with("docker/")
            || run
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .any(|word| word == "docker")
    })
}

#[cfg(test)]
mod tests;
