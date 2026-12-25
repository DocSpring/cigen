//! #474: a cache or an artifact restored into the runner's temporary directory through a path
//! relative to the workspace (`../../_temp/d`, `${{ github.workspace }}/../../_temp/d`) is a
//! restore into temp like `/tmp/d` is: a later step that reads from it makes the job always run.

mod support;

use support::working_directory::always_runs_warning;

/// A job that restores `tools/` from a cache to `path`, then reads `read`.
fn repo(uses: &str, path: &str, read: &str) -> support::fixture_repo::FixtureRepo {
    let repo = support::fixture_repo::FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n          - uses: {uses}\n            with:\n              \
             path: '{path}'\n              key: tools-${{{{ hashFiles('tools/**') }}}}\n          \
             - run:\n              name: Run tests\n              command: {read}\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("tools/conf", "one\n");
    repo
}

/// Reads of the restored file, written out so nothing else in them is refused.
const READS: [&str; 8] = [
    "cat /home/runner/work/_temp/d/conf",
    "cp /home/runner/work/_temp/d/conf src/conf",
    "cat ../../_temp/d/conf",
    // A `..` past a variable or an expression can land anywhere.
    "cat \"$PWD/../../_temp/d/conf\"",
    "cat \"$GITHUB_WORKSPACE/../../_temp/d/conf\"",
    "cat \"${{ github.workspace }}/../../_temp/d/conf\"",
    // `~` is `/home/runner`, so this climbs into `/home/runner/work/_temp`.
    "cat ~/../../home/runner/work/_temp/d/conf",
    "cat $HOME/../../home/runner/work/_temp/d/conf",
];

#[test]
fn a_restore_into_temp_through_the_workspace_always_runs() {
    for uses in ["actions/cache@v4", "actions/cache/restore@v4"] {
        for path in [
            // The control: written as the temporary directory itself.
            "/home/runner/work/_temp/d",
            "../../_temp/d",
            "./../../_temp/d",
            "${{ github.workspace }}/../../_temp/d",
            "../../_temp/d/*.conf",
        ] {
            for read in READS {
                let repo = repo(uses, path, read);
                let warning = always_runs_warning(&repo);
                // A read through a variable may be refused for the variable first.
                let restored =
                    "a path under a directory outside the project a cache or an artifact restored";
                assert!(
                    warning
                        .as_deref()
                        .is_some_and(|warning| warning.contains(restored)
                            || (read.contains('$') && support::says_refused(warning))),
                    "{uses} to {path}, then `{read}`: the job must always run\n{warning:?}"
                );
            }
        }
    }
}

/// A restore that stays in the workspace is no restore into temp: the job reads.
#[test]
fn a_restore_inside_the_workspace_still_reads() {
    for path in ["d", "./d", "${{ github.workspace }}/d", "../repo/d"] {
        let repo = repo(
            "actions/cache@v4",
            path,
            "cat /home/runner/work/_temp/d/conf",
        );
        assert_eq!(always_runs_warning(&repo), None, "{path}");
    }
}
