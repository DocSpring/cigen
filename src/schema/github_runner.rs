//! Whether a job runs in a container on GitHub Actions. The GitHub provider decides `runs-on` and
//! `container:` with these, and modules decide their steps' shell with them: in a container job
//! a run step with no `shell:` runs `sh` in the container, and one with `shell: bash` fails where
//! the image has no bash (alpine, busybox).
use super::platform::{Platform, STATED_PLATFORMS, parse_stated, with_stated};
use super::{Job, RunnerLabels, runner_platforms};
use crate::config::{ConfigError, ErrorCode};
use serde_yaml::Value;

/// A job's `image` is a container image, not a runner label: it isn't empty or an expression
/// (`${{ matrix.os }}`, passed through as `runs-on`), and it has a `:` or `/` (`ubuntu:24.04`) or
/// names no runner OS. A runner label never contains `:` or `/`. A runner vendor's label reads as
/// the GitHub label it mirrors (`depot-ubuntu-24.04`, [`super::vendor_labels`]).
pub fn is_container_image(image: &str) -> bool {
    let image = image.trim();
    if image.is_empty() || image.starts_with("${{") {
        return false;
    }
    // A vendor's label, even one cigen doesn't know, is a runner label.
    let Some(image) = super::vendor_labels::github_label(image) else {
        return false;
    };
    let is_runner_label = !image.contains([':', '/'])
        && ["ubuntu", "macos", "windows"]
            .iter()
            .any(|os| image.starts_with(os));
    !is_runner_label
}

impl Job {
    /// The job runs in a container on GitHub Actions: its `github:` keys set `container:`, or
    /// they set no `runs-on` and its `image` is a container image.
    pub fn runs_in_github_container(&self) -> bool {
        let github = self.github.as_ref();
        let has = |key: &str| github.is_some_and(|keys| keys.contains_key(Value::from(key)));
        has("container") || (!has("runs-on") && is_container_image(&self.image))
    }

    /// The platform of each run of the job on GitHub (`runner_platforms`), from its `github:`
    /// keys and `image`, before its `runner_platform` fills in a run cigen can't resolve. With
    /// `default`, the workflow's `runs_on` the job takes (`CigenConfig::default_runs_on`), it
    /// runs there, and a container `image` stays its container.
    pub fn github_runs(&self, default: Option<&RunnerLabels>) -> Vec<Option<Platform>> {
        let block = self.github.as_ref();
        let get = |key: &str| block.and_then(|keys| keys.get(Value::from(key)));
        let default = default.map(RunnerLabels::to_yaml);
        runner_platforms(
            get("runs-on").or(default.as_ref()),
            &self.image,
            get("container").is_some() || (default.is_some() && is_container_image(&self.image)),
            get("strategy"),
        )
    }

    /// Whether every run of the job on GitHub is on a GitHub-hosted runner (`schema::hosted`), as
    /// `github_runs` reads its runner: a new machine for each job.
    pub fn github_hosted(&self, default: Option<&RunnerLabels>) -> bool {
        let block = self.github.as_ref();
        let get = |key: &str| block.and_then(|keys| keys.get(Value::from(key)));
        let default = default.map(RunnerLabels::to_yaml);
        super::hosted(
            get("runs-on").or(default.as_ref()),
            &self.image,
            get("container").is_some() || (default.is_some() && is_container_image(&self.image)),
            get("strategy"),
        )
    }

    /// Whether every run of the job on GitHub is on a GitHub-hosted Linux runner
    /// (`schema::hosted_linux`), or in a container on one: a machine whose workspace is
    /// case-sensitive. A self-hosted runner's labels and a `runner_platform` say the OS, never the
    /// file system (ext4's casefold, a workspace mounted from a Mac), so neither counts.
    pub fn github_hosted_linux(&self, default: Option<&RunnerLabels>) -> bool {
        let block = self.github.as_ref();
        let get = |key: &str| block.and_then(|keys| keys.get(Value::from(key)));
        let default = default.map(RunnerLabels::to_yaml);
        let runs_on = get("runs-on").or(default.as_ref());
        let strategy = get("strategy");
        let container = get("container").is_some()
            || (get("runs-on").is_none() && is_container_image(&self.image));
        match (container, runs_on) {
            (true, None) => true,
            (true, Some(runs_on)) => super::hosted_linux(Some(runs_on), "", false, strategy),
            (false, runs_on) => super::hosted_linux(runs_on, &self.image, false, strategy),
        }
    }

    /// Whether every run of the job on GitHub lands on one architecture by its labels alone
    /// (`schema::runner_arch_fixed`, the planner's test), read as `github_runs` reads them.
    pub fn github_arch_fixed(&self, default: Option<&RunnerLabels>) -> bool {
        let block = self.github.as_ref();
        let get = |key: &str| block.and_then(|keys| keys.get(Value::from(key)));
        let default = default.map(RunnerLabels::to_yaml);
        super::runner_arch_fixed(
            get("runs-on").or(default.as_ref()),
            &self.image,
            get("container").is_some() || (default.is_some() && is_container_image(&self.image)),
            get("strategy"),
        )
        .into_iter()
        .all(|fixed| fixed)
    }

    /// `github_runs`, with the job's `runner_platform` standing in for a run cigen can't resolve.
    pub fn github_platforms(&self, default: Option<&RunnerLabels>) -> Vec<Option<Platform>> {
        let stated = self.runner_platform.as_deref().and_then(parse_stated);
        with_stated(self.github_runs(default), stated)
    }
}

/// A job's `runner_platform` that cigen can't use: a value it doesn't know, a config without
/// GitHub (only GitHub runners can be expressions), or a job whose every run cigen already
/// resolves, where the stated platform could only disagree with the runner's labels.
pub(super) fn runner_platform_error(
    job_id: &str,
    job: &Job,
    default: Option<&RunnerLabels>,
    providers: &[&str],
) -> Option<ConfigError> {
    let stated = job.runner_platform.as_deref()?;
    let workflow = job.workflow.as_deref().unwrap_or_default();
    let error = |message: String, suggestion: String| {
        ConfigError::new(ErrorCode::InvalidValue, message)
            .at(&["workflows", workflow, "jobs", job_id, "runner_platform"])
            .suggest(suggestion)
    };
    let Some(platform) = parse_stated(stated) else {
        return Some(error(
            format!("job `{job_id}` has `runner_platform: {stated}`, which isn't a platform"),
            format!("Use one of {STATED_PLATFORMS}."),
        ));
    };
    // A container job runs in its image on a Linux runner, whatever `runs-on` says.
    let container = is_container_image(&job.image)
        || job
            .github
            .as_ref()
            .is_some_and(|keys| keys.contains_key(Value::from("container")));
    if container && platform.os != super::RunnerOs::Linux {
        return Some(error(
            format!(
                "job `{job_id}` runs in a container, which GitHub runs only on Linux, but has `runner_platform: {stated}`"
            ),
            "State `linux` (or `linux-x64` or `linux-arm64`).".to_string(),
        ));
    }
    if !providers.contains(&"github") {
        return Some(error(
            format!("job `{job_id}` has `runner_platform`, which only GitHub Actions uses"),
            "Remove it: a CircleCI job's executor names its platform.".to_string(),
        ));
    }
    let runs = job.github_runs(default);
    // The planner's own test (`runner_arch_fixed`): `runner_platform` is refused only where the
    // labels already fix the platform, so it's never refused where the planner asks for it.
    if runs.iter().all(Option::is_some) && job.github_arch_fixed(default) {
        let names: Vec<String> = runs.iter().flatten().map(|run| run.name()).collect();
        return Some(error(
            format!(
                "job `{job_id}` has `runner_platform: {stated}`, but cigen can tell its runner's platform ({})",
                names.join(", ")
            ),
            "Remove `runner_platform`: it's only for a runner whose labels don't fix its platform (an expression, a self-hosted pool, a runner group or a larger runner's own name).".to_string(),
        ));
    }
    // A label that says the OS (`ubuntu-24.04-8core`) leaves only the architecture to state.
    if let Some(run) = runs.iter().flatten().find(|run| run.os != platform.os) {
        return Some(error(
            format!(
                "job `{job_id}` has `runner_platform: {stated}`, but its runner's labels say {}",
                run.os.name()
            ),
            format!(
                "State the architecture on {} (such as `{}-x64`), or fix `runs-on`.",
                run.os.name(),
                run.os.stated_name()
            ),
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::is_container_image;
    use crate::schema::Job;

    fn job(yaml: &str) -> Job {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn images_and_runner_labels() {
        for image in [
            "rust:latest",
            "alpine",
            "ghcr.io/org/image",
            "ubuntu:24.04",
            "depot-ubuntu:24.04",
            "depot/ubuntu",
            "ghcr.io/x/depot-ubuntu",
        ] {
            assert!(is_container_image(image), "{image}");
        }
        for image in [
            "",
            "ubuntu-latest",
            "macos-15",
            "windows-latest",
            "${{ matrix.os }}",
            // Depot's runner labels, read as the GitHub label they mirror.
            "depot-ubuntu-24.04",
            "depot-windows-2025-8",
            "depot-macos-15",
            // One Depot doesn't document is still a runner label, not an image.
            "depot-macos-13",
        ] {
            assert!(!is_container_image(image), "{image}");
        }
    }

    #[test]
    fn github_keys_override_the_image() {
        assert!(job("image: alpine:3.20\nsteps: []").runs_in_github_container());
        assert!(!job("image: ubuntu-latest\nsteps: []").runs_in_github_container());
        let container = "image: ubuntu-latest\ngithub:\n  container: alpine\nsteps: []";
        assert!(job(container).runs_in_github_container());
        let runs_on = "image: alpine:3.20\ngithub:\n  runs-on: self-hosted\nsteps: []";
        assert!(!job(runs_on).runs_in_github_container());
    }

    /// `runner_platform` is checked: a value cigen knows, a config with GitHub, and a job whose
    /// runner cigen can't resolve, so the stated platform never contradicts a label.
    #[test]
    fn runner_platform_errors() {
        let error = |yaml: &str, providers: &[&str]| {
            super::runner_platform_error("test", &job(yaml), None, providers).map(|e| e.message)
        };
        let expression = "github: { runs-on: '${{ vars.RUNNER }}' }\nsteps: []\n";
        let github = &["github"][..];
        assert_eq!(
            error(&format!("{expression}runner_platform: linux-x64"), github),
            None
        );
        assert_eq!(error(expression, github), None);
        let unknown = error(&format!("{expression}runner_platform: ubuntu"), github).unwrap();
        assert!(unknown.contains("isn't a platform"), "{unknown}");
        let circleci = error(
            &format!("{expression}runner_platform: linux"),
            &["circleci"],
        );
        assert!(circleci.unwrap().contains("only GitHub Actions"));
        for resolved in [
            "github: { runs-on: ubuntu-latest }\nsteps: []\n",
            "image: rust:latest\nsteps: []\n",
            "steps: []\n",
        ] {
            let found = error(&format!("{resolved}runner_platform: linux-x64"), github);
            let found = found.unwrap_or_else(|| panic!("no error for {resolved:?}"));
            assert!(
                found.contains("cigen can tell its runner's platform (Linux x64)"),
                "{found}"
            );
        }
        // Labels that say the OS but not the architecture take it from `runner_platform`, as the
        // planner asks: a larger runner's own name, or a self-hosted pool.
        for unfixed in [
            "github: { runs-on: ubuntu-24.04-8core }\nsteps: []\n",
            "github: { runs-on: ubuntu-24.04-arm-8core }\nsteps: []\n",
            "github: { runs-on: [self-hosted, linux] }\nsteps: []\n",
        ] {
            for stated in ["linux-x64", "linux-arm64"] {
                let found = error(&format!("{unfixed}runner_platform: {stated}"), github);
                assert_eq!(found, None, "{unfixed:?} {stated}");
            }
            let other = error(&format!("{unfixed}runner_platform: windows-x64"), github).unwrap();
            assert!(other.contains("its runner's labels say Linux"), "{other}");
        }
        // A container job can only state Linux.
        let container =
            "image: rust:latest\ngithub: { runs-on: '${{ vars.RUNNER }}' }\nsteps: []\n";
        let found = error(&format!("{container}runner_platform: macos"), github).unwrap();
        assert!(found.contains("only on Linux"), "{found}");
        assert_eq!(
            error(&format!("{container}runner_platform: linux-arm64"), github),
            None
        );
        let block = "github: { runs-on: '${{ vars.RUNNER }}', container: alpine }\nsteps: []\n";
        assert!(error(&format!("{block}runner_platform: windows"), github).is_some());
        // A matrix with one entry cigen can't resolve takes a stated platform for that entry.
        let matrix = "github:\n  runs-on: '${{ matrix.os }}'\n  strategy:\n    matrix:\n      os: [ubuntu-latest, '${{ vars.RUNNER }}']\nsteps: []\nrunner_platform: linux\n";
        assert_eq!(error(matrix, github), None);
    }
}
