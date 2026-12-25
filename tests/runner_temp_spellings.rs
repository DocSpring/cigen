//! #916: every GitHub-hosted runner's temporary directory is `$RUNNER_TEMP`, however it's
//! spelled: Linux's `/home/runner/work/_temp`, macOS's `/Users/runner/work/_temp`, a container
//! job's `/__w/_temp` and Windows' `D:\a\_temp` (any drive letter). A cache restored there in one spelling and read
//! in another makes the job always run.

mod support;

use support::working_directory::always_runs_warning;

/// A job that restores `tools/` from a cache to `path`, then reads `read`.
fn repo(path: &str, read: &str) -> support::fixture_repo::FixtureRepo {
    let repo = support::fixture_repo::FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n          - uses: actions/cache/restore@v4\n            with:\n              \
             path: '{path}'\n              key: tools-${{{{ hashFiles('tools/**') }}}}\n          \
             - run:\n              name: Run tests\n              command: {read}\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("tools/conf", "one\n");
    repo
}

const RESTORED: &str =
    "a path under a directory outside the project a cache or an artifact restored";

#[test]
fn each_runners_temp_directory_is_runner_temp() {
    for path in [
        "/home/runner/work/_temp/d",
        "/Users/runner/work/_temp/d",
        "/__w/_temp/d",
        "D:/a/_temp/d",
        "D:\\a\\_temp\\d",
        "d:/a/_temp/d",
        // Larger runners and some images keep it on C.
        "C:\\a\\_temp\\d",
        "../../_temp/d",
    ] {
        for read in [
            "cat /home/runner/work/_temp/d/conf",
            "cat /Users/runner/work/_temp/d/conf",
            "cat /__w/_temp/d/conf",
            "cat D:/a/_temp/d/conf",
            "cat C:/a/_temp/d/conf",
        ] {
            let warning = always_runs_warning(&repo(path, read));
            assert!(
                warning
                    .as_deref()
                    .is_some_and(|warning| warning.contains(RESTORED)),
                "{path} then {read}: {warning:?}"
            );
        }
    }
}

/// The control: a directory named like one elsewhere is no temporary directory. A restore there
/// is one outside the project, which a read of the runner's own temporary directory doesn't
/// name.
#[test]
fn a_directory_named_like_one_elsewhere_isnt() {
    for path in [
        "/Users/someone/work/_temp/d",
        "/__w/x/_temp/d",
        "E:/b/_temp/d",
    ] {
        let read = "cat /home/runner/work/_temp/d/conf";
        assert_eq!(always_runs_warning(&repo(path, read)), None, "{path}");
    }
}
