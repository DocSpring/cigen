//! The shared scripts as each kind of dialect fills them.
use super::Dialect;

fn dialect(run_dir: &'static str) -> Dialect {
    Dialect {
        error: "cigen_error() { echo \"$1: $2\" >&2; }",
        cache_dir: "/tmp/cigen/outputs",
        run_dir,
        cache_source: "its cache entry",
        run_source: "this run's copy",
        skipped_fix: "Rerun it.",
        ran_fix: ": gone. Rerun it.",
        tar: "tar",
        matched_key: false,
    }
}

#[test]
fn every_marker_is_filled() {
    for dialect in [dialect("/tmp/cigen/outputs"), dialect("/tmp/run")] {
        for script in [dialect.pack(), dialect.clear(), dialect.unpack()] {
            let marker = script
                .split('@')
                .skip(1)
                .any(|after| after.starts_with(|c: char| c.is_ascii_uppercase()));
            assert!(!marker, "{script}");
            assert!(script.starts_with(dialect.error), "{script}");
        }
    }
}

/// Where one directory holds both tars, the producer doesn't copy its tar onto itself (`cp`
/// fails on the same file), and a job clears the one copy.
#[test]
fn one_directory_holds_one_tar() {
    let one = dialect("/tmp/cigen/outputs");
    assert!(!one.pack().contains("cp "), "{}", one.pack());
    assert_eq!(
        one.clear().lines().last(),
        Some("rm -f \"/tmp/cigen/outputs/$CIGEN_PRODUCER.tar\"")
    );
    let two = dialect("/tmp/run");
    assert!(
        two.pack()
            .contains("cp \"/tmp/cigen/outputs/$CIGEN_JOB.tar\" \"/tmp/run/\"")
    );
    assert!(two.clear().contains("\"/tmp/run/$CIGEN_PRODUCER.tar\""));
}

/// A dialect's text is pasted as it is, never read for markers.
#[test]
fn dialect_text_is_never_filled() {
    let mut odd = dialect("/tmp/run");
    odd.skipped_fix = "Rerun @RUN@.";
    assert!(odd.unpack().contains("Rerun @RUN@."), "{}", odd.unpack());
}

#[test]
fn only_a_restore_that_names_its_key_checks_it() {
    let mut checks = dialect("/tmp/run");
    assert!(!checks.unpack().contains("CIGEN_RESTORED"));
    checks.matched_key = true;
    assert!(
        checks
            .unpack()
            .contains("[ \"$CIGEN_RESTORED\" != \"$CIGEN_KEY\" ]")
    );
}
