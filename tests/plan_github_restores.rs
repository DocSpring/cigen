//! `cigen plan --restores`, the edges over which a job restores a producer's `artifacts:`.

mod support;

/// Only `--github-decide` reads `--restores`: with `--github-hashes` or `--circleci-continue`
/// it's an error, never left out in silence.
#[test]
fn restores_is_refused_where_nothing_reads_it() {
    for mode in [
        &["--github-hashes"][..],
        &[
            "--circleci-continue",
            "main.yml",
            "--passed",
            "p",
            "--output",
            "o",
        ][..],
    ] {
        let output = support::cigen()
            .arg("plan")
            .args(mode)
            .args(["--restores", "test=build"])
            .env("GITHUB_OUTPUT", "/dev/null")
            .output()
            .unwrap();
        assert!(!output.status.success(), "{mode:?}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("cannot be used with"),
            "{mode:?}: {output:?}"
        );
    }
}
