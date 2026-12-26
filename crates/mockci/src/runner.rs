//! The runner a job asks for. mockci runs every job on its own host; the label only changes
//! what the job is told and which shell a step gets.
use crate::workflow::Job;

impl Job {
    /// `runner.os` and `RUNNER_OS` for the job's runner labels: `Windows` when one is
    /// `windows-*` (a self-hosted runner's `Windows` label included), `macOS` for `macos-*` or
    /// `xcode-*`, otherwise `Linux`.
    pub fn runner_os(&self) -> &'static str {
        let has = |prefix: &str| {
            self.runs_on
                .iter()
                .any(|label| label.trim().to_ascii_lowercase().starts_with(prefix))
        };
        if has("windows") {
            "Windows"
        } else if has("macos") || has("xcode-") {
            "macOS"
        } else {
            "Linux"
        }
    }

    /// Whether the job runs on a GitHub-hosted Linux or macOS runner (an `ubuntu-*` or
    /// `macos-*` label, no `self-hosted`, not in a container), whose workspace
    /// (`/home/runner/work/<repo>/<repo>`) is three folders under its home. `actions/cache`
    /// stores a `~/` path relative to the workspace, so where another OS restores it depends on
    /// that layout (`Cache::restore`).
    pub fn hosted_unix(&self) -> bool {
        let labels: Vec<String> = self
            .runs_on
            .iter()
            .map(|label| label.trim().to_ascii_lowercase())
            .collect();
        self.container.is_none()
            && !labels.iter().any(|label| label == "self-hosted")
            && labels
                .iter()
                .any(|label| label.starts_with("ubuntu-") || label.starts_with("macos-"))
    }

    /// `runner.arch` and `RUNNER_ARCH` for the job's runner labels, as GitHub's hosted runners
    /// name them: `ARM64` for a `-arm` label (`ubuntu-24.04-arm`), a macOS label from 14 on
    /// (`macos-latest`, `xcode-*`; not `macos-13`, a `-large` or an `-intel` one), or a
    /// self-hosted runner's `ARM64` label; otherwise `X64`. mockci runs the job on its own host
    /// either way.
    pub fn runner_arch(&self) -> &'static str {
        self.runner_arch_in("X64")
    }

    /// [`Job::runner_arch`], with a self-hosted label set that names no architecture landing on
    /// `pool` (`Simulator::pool_arch`).
    pub(crate) fn runner_arch_in(&self, pool: &'static str) -> &'static str {
        let labels: Vec<String> = self
            .runs_on
            .iter()
            .map(|label| label.trim().to_ascii_lowercase())
            .collect();
        // A label that names the architecture: `X64`, `ARM64`, or a suffix (`-arm`, `-intel`).
        let named = labels.iter().any(|label| {
            matches!(label.as_str(), "x64" | "arm64")
                || ["-arm", "-arm64", "-x64", "-intel"]
                    .iter()
                    .any(|suffix| label.ends_with(suffix))
        });
        // A self-hosted runner's labels, or a larger runner's own name (`ubuntu-24.04-8core`),
        // are its owner's: without an architecture label, either kind of machine can serve them.
        let hosted_image = labels.iter().any(|label| hosted_image(label));
        if (labels.iter().any(|label| label == "self-hosted") || !hosted_image) && !named {
            return pool;
        }
        let arm = self.runs_on.iter().any(|label| {
            let label = label.trim().to_ascii_lowercase();
            let apple = label
                .strip_prefix("macos-")
                .or_else(|| label.strip_prefix("xcode-"));
            label.ends_with("-arm")
                || label.ends_with("-arm64")
                || label == "arm64"
                || apple.is_some_and(|rest| {
                    rest != "13"
                        && !rest.starts_with("13-")
                        && !rest.ends_with("-large")
                        && !rest.ends_with("-intel")
                })
        });
        if arm { "ARM64" } else { "X64" }
    }
}

impl crate::sim::Simulator {
    /// The job with the expressions in its `runs-on` labels evaluated from `github`, `vars` and
    /// `matrix` (a matrix entry's values, else empty; `inputs` empty), as GitHub evaluates it
    /// before the job starts, so `runner.os` follows a repository variable, the variable of the
    /// environment the job names, or the entry's `matrix.os`. `None` for a literal label, or for
    /// an expression mockci can't evaluate here (one reading `needs`), which stays as written and
    /// counts as Linux.
    pub(crate) fn resolve_runs_on(
        &self,
        job: &Job,
        github: &crate::expr::Value,
        matrix: &crate::expr::Value,
    ) -> Option<Job> {
        use crate::expr::{Scope, Status, Value, interpolate};
        if !job.runs_on.iter().any(|label| label.contains("${{")) {
            return None;
        }
        let scope = |vars: Value| Scope {
            contexts: Value::object([
                ("github", github.clone()),
                ("matrix", matrix.clone()),
                ("vars", vars),
                ("inputs", Value::object::<&str>([])),
            ]),
            status: Status::Success,
            cancelled: false,
            workspace: None,
        };
        // The environment's name, from what the job's `if:` sees; `''` names none.
        let environment = job
            .environment
            .as_ref()
            .and_then(|name| interpolate(name, &scope(self.vars_context(None))).ok())
            .filter(|name| !name.is_empty());
        let scope = scope(self.vars_context(environment.as_deref()));
        // Each label evaluated; one mockci can't evaluate leaves the job as written. A label
        // that is one expression giving a list (`${{ fromJSON(vars.RUNNER) }}` with
        // `["self-hosted", "linux"]`) is that list of labels, as on GitHub.
        let runs_on = job
            .runs_on
            .iter()
            .map(|label| {
                let source = label
                    .trim()
                    .strip_prefix("${{")
                    .and_then(|rest| rest.strip_suffix("}}"))
                    .filter(|source| !source.contains("${{"));
                if let Some(Ok(Value::Array(items))) =
                    source.map(|source| crate::expr::value(source, &scope))
                {
                    return Some(items.iter().map(Value::to_interpolated_string).collect());
                }
                interpolate(label, &scope).ok().map(|value| vec![value])
            })
            .collect::<Option<Vec<_>>>()?
            .concat();
        Some(Job {
            runs_on,
            ..job.clone()
        })
    }
}

/// A directory of the tools a hosted Windows or macOS image has that a Linux host may lack, for
/// a job on `runner_os` with `temp` as its temporary directory: Git Bash's `cygpath` on
/// Windows (mockci's paths are already POSIX, so `cygpath -u` prints its path), and GNU tar as
/// `gtar` on macOS (whose own `tar` is bsdtar). `None` for Linux.
pub(crate) fn image_tools(
    runner_os: &str,
    temp: &std::path::Path,
) -> anyhow::Result<Option<String>> {
    let tools: Vec<(&str, String)> = match runner_os {
        "Windows" => vec![(
            "cygpath",
            "#!/bin/sh\n[ \"$1\" = -u ] && shift\nprintf '%s\\n' \"$1\"\n".to_string(),
        )],
        // GNU tar is `gtar`; `tar` is bsdtar, which has no `--skip-old-files`. Both run the
        // host's GNU tar, and `tar` refuses that option as bsdtar does.
        "macOS" => {
            let host = host_tar()?;
            vec![
                ("gtar", format!("#!/bin/sh\nexec '{host}' \"$@\"\n")),
                (
                    "tar",
                    format!(
                        "#!/bin/sh\nfor arg in \"$@\"; do\n  case \"$arg\" in\n    --skip-old-files) echo 'tar: Option --skip-old-files is not supported' >&2; exit 1 ;;\n  esac\ndone\nexec '{host}' \"$@\"\n"
                    ),
                ),
            ]
        }
        _ => return Ok(None),
    };
    let dir = temp.with_file_name("image-tools");
    std::fs::create_dir_all(&dir)?;
    for (name, text) in tools {
        let path = dir.join(name);
        std::fs::write(&path, text)?;
        crate::make_executable(&path)?;
    }
    Ok(Some(dir.to_string_lossy().into_owned()))
}

/// The host's `tar`, by its `PATH`.
fn host_tar() -> anyhow::Result<String> {
    std::env::var("PATH")
        .unwrap_or_default()
        .split(':')
        .map(|dir| std::path::Path::new(dir).join("tar"))
        .find(|path| path.is_file())
        .map(|path| path.to_string_lossy().into_owned())
        .ok_or_else(|| anyhow::anyhow!("mockci needs a GNU tar on PATH for a macOS job's `gtar`"))
}

/// Whether `label` (lowercase) is one of GitHub's own hosted images: `ubuntu-latest` or
/// `ubuntu-<yy.mm>`, `windows-latest`, `windows-<yyyy>` or `windows-11-arm`, `macos-latest` or
/// `macos-<n>`, each with the suffixes GitHub gives them. A larger runner's own name isn't.
fn hosted_image(label: &str) -> bool {
    let two_digits = |part: &str| part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit());
    if let Some(rest) = label.strip_prefix("ubuntu-") {
        let image = rest.strip_suffix("-arm").unwrap_or(rest);
        return image == "latest"
            || image
                .split_once('.')
                .is_some_and(|(year, month)| two_digits(year) && two_digits(month));
    }
    if let Some(version) = label.strip_prefix("windows-") {
        return version == "latest"
            || version == "11-arm"
            || (version.len() == 4 && version.bytes().all(|byte| byte.is_ascii_digit()));
    }
    if let Some(rest) = label
        .strip_prefix("macos-")
        .or_else(|| label.strip_prefix("xcode-"))
    {
        let image = ["-large", "-xlarge", "-intel"]
            .iter()
            .find_map(|size| rest.strip_suffix(size))
            .unwrap_or(rest);
        return image == "latest"
            || label.starts_with("xcode-")
            || (!image.is_empty() && image.bytes().all(|byte| byte.is_ascii_digit()));
    }
    false
}
