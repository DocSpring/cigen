//! #1109: `xcrun simctl`'s device subcommands (`boot`, `bootstatus`, `shutdown`, `erase`, `list`)
//! take device IDs, names and flags, never a repository file, so a value cigen can't see there names
//! no script. Every other `xcrun` tool may run or read a repository file, and is still refused.

mod support;

use support::fixture_repo::FixtureRepo;

fn validate(first: &str) -> std::process::Output {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: macos-15\n        \
             inputs: ['src/**']\n        steps:\n          - run: {first:?}\n          \
             - run: {{ name: Run tests, command: sh src/check.sh }}\n"
        ),
    )
    .write("src/check.sh", "echo checked\n");
    repo.commit("a job");
    support::cigen()
        .current_dir(repo.path())
        .args(["validate"])
        .output()
        .unwrap()
}

#[test]
fn simctl_device_commands_are_accepted() {
    for first in [
        "device=$(xcrun simctl list devices available --json | jq -r '.devices | .[0].name')\nxcrun simctl boot \"$device\"",
        "xcrun simctl bootstatus \"$E2E_DEVICE\" -b",
        "xcrun simctl shutdown \"$DEVICE\"",
        "xcrun simctl erase \"$DEVICE\"",
    ] {
        let output = validate(first);
        assert!(output.status.success(), "{first}: {output:?}");
    }
}

#[test]
fn other_xcrun_tools_and_simctl_commands_are_refused() {
    for first in [
        // A tool that runs or reads a repository file.
        "xcrun swift \"$f\"",
        "xcrun clang \"$SRC\" -o /tmp/a",
        // simctl commands that run a program or read a file.
        "xcrun simctl spawn \"$DEVICE\" \"$TOOL\"",
        "xcrun simctl install \"$DEVICE\" \"$APP\"",
        // The subcommand itself unseen.
        "xcrun simctl \"$ACTION\" booted",
        // A function named `xcrun` would run in place of the real one, whatever its body.
        "xcrun() { echo \"$3\"; }; xcrun simctl boot \"$DEVICE\"",
    ] {
        let output = validate(first);
        assert!(!output.status.success(), "{first}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("can't read all of it"), "{first}: {stderr}");
    }
}
