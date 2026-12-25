//! #475: GitHub resolves an action's owner and repository in any case, so `Actions/Cache@v4`
//! is `actions/cache`. A restore into a temporary directory is read as one whatever the case of
//! the action's name, and a later literal read from it makes the job always run.

mod support;

use support::working_directory::always_runs_warning;

#[test]
fn a_restore_is_read_whatever_the_case_of_the_actions_name() {
    for uses in [
        "Actions/Cache@v4",
        "ACTIONS/CACHE@v4",
        "Actions/Cache/Restore@v4",
        "actions/CACHE/restore@v4",
        "Actions/Download-Artifact@v4",
    ] {
        let repo = support::fixture_repo::FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!(
                "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
                 inputs: ['src/**']\n        steps:\n          - uses: {uses}\n            with:\n              \
                 path: /tmp/d\n              key: tools-${{{{ hashFiles('tools/**') }}}}\n          \
                 - run:\n              name: Run tests\n              command: cat /tmp/d/conf\n"
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n");
        let warning = always_runs_warning(&repo);
        assert!(
            warning.as_deref().is_some_and(|warning| warning.contains(
                "a path under a directory outside the project a cache or an artifact restored"
            )),
            "{uses}: the restore must be read, so the job always runs\n{warning:?}"
        );
    }
}
