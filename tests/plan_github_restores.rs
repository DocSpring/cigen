//! `cigen plan --restores`, the edges over which a job restores a producer's `artifacts:`.

mod support;

/// `--github-decide` and `--circleci-continue` read `--restores` (`plan_circleci_restores.rs`):
/// with `--github-hashes` it's an error, never left out in silence.
#[test]
fn restores_is_refused_where_nothing_reads_it() {
    let output = support::cigen()
        .args(["plan", "--github-hashes", "--restores", "test=build"])
        .env("GITHUB_OUTPUT", "/dev/null")
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("cannot be used with"),
        "{output:?}"
    );
}
