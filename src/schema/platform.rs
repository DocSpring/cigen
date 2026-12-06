//! A runner's platform: its OS, and its architecture where its labels name one, and whether a
//! run on one platform can run the cigen an install job built on another.
use super::RunnerOs;

/// A runner's CPU architecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    X64,
    Arm64,
}

/// The OS of a run, and its architecture when the runner's labels say (`ubuntu-24.04-arm`,
/// `macos-13`, `[self-hosted, linux, ARM64]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform {
    pub os: RunnerOs,
    pub arch: Option<Arch>,
}

impl Platform {
    /// `Linux x64`, `macOS Arm64`, or the OS alone when the architecture isn't known.
    pub fn name(self) -> String {
        match self.arch {
            Some(Arch::X64) => format!("{} x64", self.os.name()),
            Some(Arch::Arm64) => format!("{} Arm64", self.os.name()),
            None => self.os.name().to_string(),
        }
    }
}

/// The values `runner_platform` takes, as an error message lists them.
pub const STATED_PLATFORMS: &str = "`linux`, `linux-x64`, `linux-arm64`, `macos`, `macos-x64`, `macos-arm64`, `windows`, `windows-x64` or `windows-arm64`";

/// The platform a job's `runner_platform` states: an OS (`linux`, `macos`, `windows`),
/// optionally with an architecture (`-x64`, `-arm64`). `None` for anything else.
pub fn parse_stated(text: &str) -> Option<Platform> {
    let (os, arch) = match text.split_once('-') {
        Some((os, arch)) => (os, Some(arch)),
        None => (text, None),
    };
    let os = match os {
        "linux" => RunnerOs::Linux,
        "macos" => RunnerOs::MacOs,
        "windows" => RunnerOs::Windows,
        _ => return None,
    };
    let arch = match arch {
        None => None,
        Some("x64") => Some(Arch::X64),
        Some("arm64") => Some(Arch::Arm64),
        Some(_) => return None,
    };
    Some(Platform { os, arch })
}

/// Each run's platform, with `stated` (a job's `runner_platform`) standing in for a run whose
/// runner cigen couldn't resolve. Runs it could resolve keep their own.
pub fn with_stated(runs: Vec<Option<Platform>>, stated: Option<Platform>) -> Vec<Option<Platform>> {
    runs.into_iter().map(|run| run.or(stated)).collect()
}

/// The one platform every run of an install job builds on, if cigen can tell: `None` when a
/// run's runner is an expression, or runs differ (a matrix over several OSes or architectures).
pub fn build_platform(runs: &[Option<Platform>]) -> Option<Platform> {
    let first = *runs.first()?;
    runs.iter().all(|run| *run == first).then_some(first)?
}

/// Whether a run on `run` can run the cigen an install job built on `built`: the same OS, and
/// the same architecture where both are known. When cigen can't tell `built`, only a Linux run
/// can, since an install job almost always builds on Linux; a run whose own platform cigen can't
/// tell never can.
pub fn can_run_build(run: Option<Platform>, built: Option<Platform>) -> bool {
    match (run, built) {
        (Some(run), Some(built)) => {
            run.os == built.os
                && (run.arch.is_none() || built.arch.is_none() || run.arch == built.arch)
        }
        (Some(run), None) => run.os == RunnerOs::Linux,
        (None, _) => false,
    }
}

/// The architecture some runner labels name: an Arm or x64 label (`ARM64`, `X64`), or a
/// GitHub-hosted image (`ubuntu-*` and `windows-*` are x64 unless they end in `-arm`; `macos-*`
/// is Arm64 except `macos-13` and older, `-large` and `-intel`). `None` otherwise.
pub(super) fn labels_arch(labels: &[String]) -> Option<Arch> {
    let labels: Vec<String> = labels
        .iter()
        .map(|label| label.trim().to_ascii_lowercase())
        .collect();
    let any = |test: &dyn Fn(&str) -> bool| labels.iter().any(|label| test(label));
    if any(&|l| {
        matches!(l, "arm" | "arm64" | "aarch64") || l.ends_with("-arm") || l.ends_with("-arm64")
    }) {
        return Some(Arch::Arm64);
    }
    if any(&|l| {
        matches!(l, "x64" | "x86_64" | "amd64") || l.ends_with("-x64") || l.ends_with("-intel")
    }) {
        return Some(Arch::X64);
    }
    labels.iter().find_map(|label| {
        if label.starts_with("ubuntu-") || label.starts_with("windows-") {
            return Some(Arch::X64);
        }
        let version = label.strip_prefix("macos-")?;
        Some(if version.ends_with("-xlarge") {
            Arch::Arm64
        } else if version.ends_with("-large")
            || ["10", "11", "12", "13"]
                .iter()
                .any(|old| version == *old || version.starts_with(&format!("{old}-")))
        {
            Arch::X64
        } else {
            Arch::Arm64
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::runner_platforms;
    use serde_yaml::Value;

    fn platform(runs_on: &str) -> Option<Platform> {
        let runs_on: Value = serde_yaml::from_str(runs_on).unwrap();
        runner_platforms(Some(&runs_on), "", false, None)[0]
    }

    #[test]
    fn labels_name_the_architecture_where_they_can() {
        use Arch::{Arm64, X64};
        let arch = |runs_on| platform(runs_on).and_then(|p| p.arch);
        for (runs_on, expected) in [
            ("ubuntu-latest", Some(X64)),
            ("ubuntu-24.04-arm", Some(Arm64)),
            ("windows-11-arm", Some(Arm64)),
            ("windows-2025", Some(X64)),
            ("macos-latest", Some(Arm64)),
            ("macos-15", Some(Arm64)),
            ("macos-13", Some(X64)),
            ("macos-15-large", Some(X64)),
            ("macos-15-intel", Some(X64)),
            ("macos-14-xlarge", Some(Arm64)),
            ("[self-hosted, linux, ARM64]", Some(Arm64)),
            ("[self-hosted, linux, X64]", Some(X64)),
            ("[self-hosted, linux]", None),
            ("{ group: big }", None),
        ] {
            assert_eq!(arch(runs_on), expected, "{runs_on}");
        }
        let container = runner_platforms(None, "rust:latest", false, None);
        assert_eq!(container[0].unwrap().arch, Some(X64));
    }

    #[test]
    fn stated_platforms_parse_and_fill_only_unresolved_runs() {
        use Arch::{Arm64, X64};
        let platform = |os, arch| Some(Platform { os, arch });
        assert_eq!(
            parse_stated("linux-x64"),
            platform(RunnerOs::Linux, Some(X64))
        );
        assert_eq!(
            parse_stated("macos-arm64"),
            platform(RunnerOs::MacOs, Some(Arm64))
        );
        assert_eq!(parse_stated("windows"), platform(RunnerOs::Windows, None));
        for bad in [
            "",
            "Linux",
            "linux-",
            "linux-amd64",
            "ubuntu-latest",
            "linux-x64-x64",
        ] {
            assert_eq!(parse_stated(bad), None, "{bad}");
        }
        let stated = parse_stated("linux-arm64");
        let mac = platform(RunnerOs::MacOs, Some(Arm64));
        assert_eq!(with_stated(vec![None, mac], stated), [stated, mac]);
        assert_eq!(with_stated(vec![None], None), [None]);
    }

    #[test]
    fn a_run_can_run_a_build_on_its_own_os_and_architecture() {
        let linux = platform("ubuntu-latest");
        assert!(can_run_build(linux, linux));
        assert!(!can_run_build(platform("ubuntu-24.04-arm"), linux));
        assert!(!can_run_build(platform("windows-latest"), linux));
        // An architecture the labels don't name matches either.
        assert!(can_run_build(platform("[self-hosted, linux]"), linux));
        // A build on a platform cigen can't tell: only Linux runs.
        assert!(can_run_build(linux, None));
        assert!(!can_run_build(platform("macos-latest"), None));
        // A run on a platform cigen can't tell never can.
        assert!(!can_run_build(None, linux));
        assert_eq!(build_platform(&[linux, platform("windows-latest")]), None);
        assert_eq!(build_platform(&[linux, linux]), linux);
    }
}
