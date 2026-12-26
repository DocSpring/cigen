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
    runs.into_iter()
        .map(|run| match (run, stated) {
            // A larger runner's own label says the OS, and the stated platform its architecture.
            (Some(run), Some(stated)) if run.arch.is_none() && run.os == stated.os => Some(stated),
            (run, stated) => run.or(stated),
        })
        .collect()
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
    names_arch(labels).or_else(|| hosted_arch(labels))
}

/// The architecture a label in `labels` names outright: `arm64`, `X64`, or a suffix such as
/// `-arm` or `-intel`.
fn names_arch(labels: &[String]) -> Option<Arch> {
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
    None
}

/// The architecture a GitHub-hosted label's image has, as the label reads today. Only GitHub's
/// own image names count (`hosted_windows::hosted_*_label`): a larger runner's own name, such as
/// `ubuntu-24.04-arm-8core`, is its owner's choice and says nothing about the machine.
fn hosted_arch(labels: &[String]) -> Option<Arch> {
    let labels: Vec<String> = labels
        .iter()
        .map(|label| label.trim().to_ascii_lowercase())
        .collect();
    labels.iter().find_map(|label| {
        if super::hosted_windows::hosted_linux_label(label)
            || super::hosted_windows::hosted_windows_label(label)
        {
            return Some(Arch::X64);
        }
        if !super::hosted_windows::hosted_macos_label(label) {
            return None;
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

/// Whether `labels` fix the architecture every runner they match has (STATUS known problem 49).
/// A label that names it (`ARM64`, `X64`, `ubuntu-24.04-arm`, `macos-15-intel`) does, and so
/// does one GitHub-hosted label on its own: `ubuntu-*` and `windows-*` are x64 unless they
/// say `-arm` (GitHub gives Arm its own labels), and a pinned macOS version keeps its
/// architecture. `macos-latest` doesn't: it moved from Intel to Arm once and can move again.
/// Any other label set (`[self-hosted, linux]`, a runner group, a larger runner's own name)
/// could match machines of both, so it doesn't.
pub(super) fn labels_fix_arch(labels: &[String], in_group: bool) -> bool {
    if names_arch(labels).is_some() {
        return true;
    }
    let [label] = labels else {
        return false;
    };
    let lower = label.trim().to_ascii_lowercase();
    !in_group
        && (super::hosted_windows::hosted_linux_label(&lower)
            || super::hosted_windows::hosted_windows_label(&lower)
            || (super::hosted_windows::hosted_macos_label(&lower)
                && !lower.starts_with("macos-latest")))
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

    /// A larger runner's own label is a name its owner chose (`ubuntu-24.04-8core`,
    /// `ubuntu-24.04-arm-8core`), so it says the OS GitHub reads from it but no architecture.
    /// Only `runner_platform` fills the architecture in, and only for the OS the label names.
    #[test]
    fn a_larger_runners_own_label_names_no_architecture() {
        use Arch::{Arm64, X64};
        for (runs_on, os) in [
            ("ubuntu-24.04-8core", RunnerOs::Linux),
            ("ubuntu-24.04-arm-8core", RunnerOs::Linux),
            ("ubuntu-latest-16-cores", RunnerOs::Linux),
            ("windows-2022-16core", RunnerOs::Windows),
        ] {
            assert_eq!(
                platform(runs_on),
                Some(Platform { os, arch: None }),
                "{runs_on}"
            );
        }
        let stated = |runs_on: &str, stated: &str| {
            with_stated(vec![platform(runs_on)], crate::schema::parse_stated(stated))[0]
        };
        let linux = |arch| {
            Some(Platform {
                os: RunnerOs::Linux,
                arch,
            })
        };
        assert_eq!(
            stated("ubuntu-24.04-arm-8core", "linux-arm64"),
            linux(Some(Arm64))
        );
        assert_eq!(stated("ubuntu-24.04-8core", "linux-x64"), linux(Some(X64)));
        // A stated platform never overrides an architecture the labels name.
        assert_eq!(stated("ubuntu-24.04", "linux-arm64"), linux(Some(X64)));
    }

    /// Only labels that name an architecture, or one GitHub-hosted label that isn't
    /// `macos-latest`, fix it (STATUS known problem 49).
    #[test]
    fn only_some_labels_fix_the_architecture() {
        let fixed = |runs_on: &str, strategy: Option<&str>| {
            let parse = |text: &str| serde_yaml::from_str::<Value>(text).unwrap();
            crate::schema::runner_arch_fixed(
                Some(&parse(runs_on)),
                "",
                false,
                strategy.map(parse).as_ref(),
            )
        };
        for runs_on in [
            "ubuntu-latest",
            "ubuntu-24.04",
            "ubuntu-24.04-arm",
            "windows-latest",
            "windows-2025",
            "windows-11-arm",
            "macos-15",
            "macos-14-large",
            "macos-15-xlarge",
            "macos-15-intel",
            "depot-ubuntu-24.04",
            "[self-hosted, linux, ARM64]",
            "[self-hosted, linux, X64]",
            "[self-hosted, linux, arm64]",
            "{ group: big, labels: [linux, x64] }",
        ] {
            assert_eq!(fixed(runs_on, None), [true], "{runs_on}");
        }
        for runs_on in [
            "macos-latest",
            "macos-latest-large",
            "macos-latest-xlarge",
            "[self-hosted, linux]",
            "[self-hosted, macos]",
            "self-hosted",
            "[ubuntu-latest, gpu]",
            "ubuntu-latest-16-cores",
            "my-runners",
            "depot-ubuntu-24.04-gpu",
            "{ group: big }",
            "{ group: big, labels: [ubuntu-latest] }",
            "${{ vars.RUNNER }}",
            "${{ vars.OS }}-arm",
            "[]",
        ] {
            assert_eq!(fixed(runs_on, None), [false], "{runs_on}");
        }
        assert_eq!(
            fixed(
                "${{ matrix.os }}",
                Some("matrix:\n  os: [ubuntu-latest, macos-latest]")
            ),
            [true, false]
        );
        let container = crate::schema::runner_arch_fixed(None, "rust:latest", false, None);
        assert_eq!(container, [true]);
        let default = crate::schema::runner_arch_fixed(None, "", true, None);
        assert_eq!(default, [true]);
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
