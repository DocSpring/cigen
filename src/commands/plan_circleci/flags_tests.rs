//! Jobs waiting for a commit flag that isn't set (`--flags-dir`'s `off`) in CircleCI's continue
//! plan: they leave, the gate stops checking them, and a plan that can't leave them out
//! continues with every job, never fewer.
use super::{continue_config, plan_with_off};
use std::collections::BTreeSet;

const MAIN: &str = "version: 2.1\njobs:\n  build: { docker: [{ image: cimg/base:current }], steps: [{ run: make }] }\n  \
    extra: { docker: [{ image: cimg/base:current }], steps: [{ run: make extra }] }\n  \
    report: { docker: [{ image: cimg/base:current }], steps: [{ run: make report }] }\n  \
    cigen_gate: { docker: [{ image: cimg/base:current }], environment: { CIGEN_GATE_JOBS: build extra report }, steps: [{ run: check }] }\n\
    workflows:\n  ci:\n    jobs: [build, { extra: { requires: [build] } }, { report: { requires: [extra] } }, { cigen_gate: { requires: [build, extra, report] } }]\n";

fn names(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|name| name.to_string()).collect()
}

#[test]
fn an_off_job_leaves_and_the_gate_stops_checking_it() {
    let planned = plan_with_off(
        MAIN,
        &BTreeSet::new(),
        &names(&["extra", "report"]),
        &Default::default(),
        &Default::default(),
        &Default::default(),
    )
    .unwrap();
    assert_eq!(planned.off, names(&["extra", "report"]));
    assert!(planned.skipped.is_empty());
    let root: serde_yaml::Value = serde_yaml::from_str(&planned.text).unwrap();
    let jobs = root["workflows"]["ci"]["jobs"].as_sequence().unwrap();
    assert_eq!(jobs.len(), 2, "{}", planned.text);
    let gate = &root["jobs"]["cigen_gate"]["environment"]["CIGEN_GATE_JOBS"];
    assert_eq!(gate.as_str(), Some("build"), "{}", planned.text);
}

/// `MAIN` without its flag-gated jobs, `extra` and `report`: the `ungated.yml` generation writes
/// beside it.
const UNGATED: &str = "version: 2.1\njobs:\n  build: { docker: [{ image: cimg/base:current }], steps: [{ run: make }] }\n  \
    cigen_gate: { docker: [{ image: cimg/base:current }], environment: { CIGEN_GATE_JOBS: build }, steps: [{ run: check }] }\n\
    workflows:\n  ci:\n    jobs: [build, { cigen_gate: { requires: [build] } }]\n";

/// A list as `cigen flags` writes it.
fn list(names: &[&str]) -> String {
    let mut text: String = names.iter().map(|name| format!("{name}\n")).collect();
    text.push_str("# end\n");
    text
}

/// What's in the flags directory, if there is one.
enum Flags<'a> {
    /// `off` and `gated`, written as given (`None` leaves the file out).
    Lists(Option<&'a [u8]>, Option<&'a [u8]>),
    /// `--flags-dir` names a directory that doesn't exist.
    Missing,
    /// No `--flags-dir`.
    NotGiven,
}

/// Plans `MAIN`, with `ungated.yml` beside it when `ungated`, returning the result and what it
/// wrote, if anything.
fn continue_with(flags: Flags, ungated: bool) -> (anyhow::Result<()>, Option<String>) {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.yml");
    std::fs::write(&main, MAIN).unwrap();
    if ungated {
        std::fs::write(dir.path().join("ungated.yml"), UNGATED).unwrap();
    }
    let flags_dir = dir.path().join("flags");
    let given = match flags {
        Flags::Lists(off, gated) => {
            std::fs::create_dir_all(&flags_dir).unwrap();
            for (name, text) in [("off", off), ("gated", gated)] {
                if let Some(text) = text {
                    std::fs::write(flags_dir.join(name), text).unwrap();
                }
            }
            Some(flags_dir.as_path())
        }
        Flags::Missing => Some(flags_dir.as_path()),
        Flags::NotGiven => None,
    };
    let output = dir.path().join("planned.yml");
    let result = continue_config(
        &main,
        &dir.path().join("passed"),
        None,
        given,
        &[],
        &[],
        &output,
    );
    (result, std::fs::read_to_string(&output).ok())
}

const GATED: &[&str] = &["extra", "report"];

#[test]
fn the_gated_jobs_leave_when_their_flags_arent_set() {
    let (off, gated) = (list(GATED), list(GATED));
    let (result, written) = continue_with(
        Flags::Lists(Some(off.as_bytes()), Some(gated.as_bytes())),
        true,
    );
    result.unwrap();
    let written = written.unwrap();
    let root: serde_yaml::Value = serde_yaml::from_str(&written).unwrap();
    let jobs = root["workflows"]["ci"]["jobs"].as_sequence().unwrap();
    assert_eq!(jobs.len(), 2, "build and the gate stay\n{written}");
}

/// The lists say which jobs are gated, so a missing `ungated.yml` changes nothing.
#[test]
fn without_ungated_yml_the_lists_still_leave_the_gated_jobs_out() {
    let (off, gated) = (list(GATED), list(GATED));
    let (result, written) = continue_with(
        Flags::Lists(Some(off.as_bytes()), Some(gated.as_bytes())),
        false,
    );
    result.unwrap();
    let written = written.unwrap();
    let root: serde_yaml::Value = serde_yaml::from_str(&written).unwrap();
    let jobs = root["workflows"]["ci"]["jobs"].as_sequence().unwrap();
    assert_eq!(jobs.len(), 2, "build and the gate stay\n{written}");
}

/// `report` stays (its flag is set) but requires `extra`, which is off: generation refuses this,
/// so the plan does too. With gated jobs, continuing with `main.yml` would run them all, so it
/// fails and writes nothing: the setup job continues with `ungated.yml`.
#[test]
fn a_plan_that_cant_leave_an_off_job_out_fails() {
    let error = plan_with_off(
        MAIN,
        &BTreeSet::new(),
        &names(&["extra"]),
        &Default::default(),
        &Default::default(),
        &Default::default(),
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("`extra` waits for a commit flag"),
        "{error}"
    );
    let (off, gated) = (list(&["extra"]), list(GATED));
    let (result, written) = continue_with(
        Flags::Lists(Some(off.as_bytes()), Some(gated.as_bytes())),
        false,
    );
    let error = format!("{:#}", result.unwrap_err());
    assert!(
        error.contains("no job waiting for a commit flag may run"),
        "{error}"
    );
    assert_eq!(written, None);
}

/// `off` may name only jobs `gated` lists: anything else means it was written for another
/// config. The error lists the gated jobs.
#[test]
fn off_may_name_only_gated_jobs() {
    let (off, gated) = (list(&["build"]), list(GATED));
    let (result, written) = continue_with(
        Flags::Lists(Some(off.as_bytes()), Some(gated.as_bytes())),
        true,
    );
    let error = format!("{:#}", result.unwrap_err());
    assert!(
        error.contains(
            "names build, which doesn't wait for a commit flag (the jobs that do: extra, report)"
        ),
        "{error}"
    );
    assert_eq!(written, None);
}

/// A flags directory the plan can't read whole is refused, and nothing is written: a missing or
/// empty directory, a missing, empty, cut-short, non-UTF-8 or directory `off` or `gated`.
#[test]
fn a_flags_directory_it_cant_read_whole_is_refused() {
    let whole = list(GATED);
    let cases: Vec<(&str, Flags)> = vec![
        ("missing directory", Flags::Missing),
        ("empty directory", Flags::Lists(None, None)),
        ("no off", Flags::Lists(None, Some(whole.as_bytes()))),
        ("no gated", Flags::Lists(Some(whole.as_bytes()), None)),
        ("empty off", Flags::Lists(Some(b""), Some(whole.as_bytes()))),
        (
            "cut-short off",
            Flags::Lists(Some(b"extra\n"), Some(whole.as_bytes())),
        ),
        (
            "non-UTF-8 off",
            Flags::Lists(Some(b"\xff\xfe\n# end\n"), Some(whole.as_bytes())),
        ),
    ];
    for (case, flags) in cases {
        let (result, written) = continue_with(flags, true);
        assert!(result.is_err(), "{case}: planned anyway");
        assert_eq!(written, None, "{case}");
    }
    // `off` a directory.
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("off")).unwrap();
    std::fs::write(dir.path().join("gated"), &whole).unwrap();
    let error = super::continuation::read_flags(dir.path()).unwrap_err();
    assert!(error.to_string().contains("isn't a file"), "{error}");
}

/// Without `--flags-dir`, a `main.yml` with `ungated.yml` beside it has gated jobs: refused.
#[test]
fn gated_jobs_need_flags_dir() {
    let (result, written) = continue_with(Flags::NotGiven, true);
    let error = format!("{:#}", result.unwrap_err());
    assert!(error.contains("planning it needs `--flags-dir`"), "{error}");
    assert_eq!(written, None);
    // Without gated jobs, no flags are needed.
    let (result, written) = continue_with(Flags::NotGiven, false);
    result.unwrap();
    assert_eq!(written.as_deref(), Some(MAIN));
}

/// `main.yml` and `ungated.yml` older than `.cigen/` (a gated job renamed, added or taken off a
/// flag, and not regenerated): the jobs `gated` lists aren't the jobs `main.yml` gates, so the
/// plan refuses it and writes nothing, rather than leave nothing out and run the gated jobs.
#[test]
fn a_main_yml_older_than_the_config_is_refused() {
    let cases: [(&str, &[&str], bool, &str); 4] = [
        // `extra` renamed `extra_suite` in `.cigen/`.
        (
            "renamed",
            &["extra_suite", "report"],
            false,
            "has no job extra_suite",
        ),
        (
            "renamed, ungated.yml",
            &["extra_suite", "report"],
            true,
            "has no job extra_suite",
        ),
        // `report` taken off its flag, or a list for a config with no gated job.
        ("one fewer", &["extra"], true, "leaves out extra, report"),
        ("none", &[], true, "leaves out extra, report"),
    ];
    for (case, gated, ungated, expected) in cases {
        let (off, gated) = (list(gated), list(gated));
        let (result, written) = continue_with(
            Flags::Lists(Some(off.as_bytes()), Some(gated.as_bytes())),
            ungated,
        );
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains(expected), "{case}: {error}");
        assert!(error.contains("run `cigen generate`"), "{case}: {error}");
        assert_eq!(written, None, "{case}");
    }
}

/// The refusal leaves a `stale` marker in the flags directory, which the setup job reads to stop
/// rather than continue with an `ungated.yml` that may be just as old. Other failures leave none.
#[test]
fn a_stale_refusal_leaves_a_marker() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.yml");
    std::fs::write(&main, MAIN).unwrap();
    std::fs::write(dir.path().join("ungated.yml"), UNGATED).unwrap();
    let flags = dir.path().join("flags");
    std::fs::create_dir_all(&flags).unwrap();
    let output = dir.path().join("planned.yml");
    let plan = |gated: &[&str], off: &[&str]| {
        std::fs::write(flags.join("gated"), list(gated)).unwrap();
        std::fs::write(flags.join("off"), list(off)).unwrap();
        let _ = std::fs::remove_file(flags.join("stale"));
        continue_config(
            &main,
            &dir.path().join("passed"),
            None,
            Some(&flags),
            &[],
            &[],
            &output,
        )
    };
    plan(&["extra"], &["extra"]).unwrap_err();
    let marker = std::fs::read_to_string(flags.join("stale")).unwrap();
    assert!(marker.contains("run `cigen generate`"), "{marker}");
    // `off` naming a job `gated` doesn't is another config's list, not a stale one.
    plan(GATED, &["build"]).unwrap_err();
    assert!(!flags.join("stale").exists());
}
