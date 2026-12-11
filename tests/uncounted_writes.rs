//! #512: writes cigen didn't count. A download by release, run or package (`gh release download`,
//! `pip download`) is a write, a build tool reads a build file an earlier step wrote, and an
//! artifact from another run or repository is a write cigen can't list. A cache, and an artifact
//! a job this one needs uploads (whose hash is in this one's), leave the job skipping.

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::{always_runs_warning, fixture};

const UNNAMED: &str = "an earlier step wrote a file cigen can't name";

/// The job's warning, with `steps` (YAML list items under `steps:`) and `needs` on job `test`.
fn warning_with(needs: &str, steps: &str) -> Option<String> {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: rust:latest\n        \
             inputs: ['src/**']\n        steps:\n          - run:\n              name: Build\n              \
             command: echo built\n          - uses: actions/upload-artifact@v4\n            with:\n              \
             name: tools\n              path: dist/tools\n      test:\n        image: rust:latest\n        inputs: ['src/**']\n\
             {needs}        steps:\n{steps}"
        ),
    )
    .write("tools/check.sh", "echo checking\n")
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate_unless_refused();
    always_runs_warning(&repo)
}

/// A step that uses `action` with the `with:` lines `with`, then one that runs the script.
fn action_then_run(action: &str, with: &str) -> String {
    format!(
        "          - name: Get\n            uses: {action}\n            with:\n{with}          - run:\n              \
         name: Run tests\n              command: sh tools/check.sh\n"
    )
}

const NEEDS: &str = "        needs: [build]\n";
const ARTIFACT: &str = "              name: tools\n              path: tools\n";

#[test]
fn an_artifact_from_this_run_or_a_cache_leaves_the_job_skipping() {
    let same_run = action_then_run("actions/download-artifact@v4", ARTIFACT);
    assert_eq!(warning_with(NEEDS, &same_run), None);
    let cache =
        "              path: node_modules\n              key: deps-${{ hashFiles('src/**') }}\n";
    assert_eq!(
        warning_with(NEEDS, &action_then_run("actions/cache@v4", cache)),
        None
    );
    assert_eq!(
        warning_with("", &action_then_run("actions/cache@v4", cache)),
        None
    );
}

#[test]
fn an_artifact_from_elsewhere_makes_the_job_always_run() {
    for input in [
        "              run-id: ${{ github.event.workflow_run.id }}\n",
        "              repository: example/tools\n",
        "              github-token: ${{ secrets.TOKEN }}\n",
    ] {
        let steps = action_then_run(
            "actions/download-artifact@v4",
            &format!("{ARTIFACT}{input}"),
        );
        let said = warning_with(NEEDS, &steps).unwrap_or_else(|| panic!("{input}: no warning"));
        assert!(said.contains(UNNAMED), "{input}: {said}");
    }
    // A job that needs none: whatever it downloads, no job it waits for made it.
    let said = warning_with(
        "",
        &action_then_run("actions/download-artifact@v4", ARTIFACT),
    )
    .unwrap();
    assert!(said.contains(UNNAMED), "{said}");
    let third = action_then_run("dawidd6/action-download-artifact@v6", ARTIFACT);
    let said = warning_with(NEEDS, &third).unwrap();
    assert!(said.contains(UNNAMED), "{said}");
    // The action and its inputs in any case, as GitHub matches them (#668).
    for input in [
        "              Run-Id: ${{ github.event.workflow_run.id }}\n",
        "              REPOSITORY: example/tools\n",
        "              GitHub-Token: ${{ secrets.TOKEN }}\n",
        "              Name: other\n",
    ] {
        let steps = action_then_run(
            "Actions/Download-Artifact@v4",
            &format!("{ARTIFACT}{input}"),
        );
        let said = warning_with(NEEDS, &steps).unwrap_or_else(|| panic!("{input}: no warning"));
        assert!(said.contains(UNNAMED), "{input}: {said}");
    }
    // A capitalised `Pattern` may match any job's artifact.
    let pattern = action_then_run(
        "actions/download-artifact@v4",
        "              Pattern: tool*\n              path: tools\n",
    );
    let said = warning_with(NEEDS, &pattern).unwrap();
    assert!(said.contains(UNNAMED), "{said}");
}

/// A one-step job running `command`.
fn one_step(command: &str) -> Option<String> {
    let step = format!(
        "          - run:\n              name: Run tests\n              command: |\n{command}"
    );
    always_runs_warning(&fixture("", "", &step))
}

#[test]
fn a_download_by_release_run_or_package_is_a_write() {
    for download in [
        "gh release download v1 -p check.sh -D tools --clobber",
        "gh run download 1 -n tools -D tools",
        "pip download -d tools example",
        "pip3 download --dest tools example",
        "gh repo clone o/tools tools",
        "gh pr checkout 12",
        "gh gist clone abc tools",
        "pip install -t tools example",
        "aria2c -d tools https://example.com/check.sh",
        "http --download https://example.com/check.sh",
        "curl -K tools.curlrc",
        "svn checkout https://example.com/svn/tools tools",
        "svn export https://example.com/svn/tools tools",
        "hg clone https://example.com/hg/tools tools",
        "cargo vendor tools",
        "cargo install --root tools example",
        "go get example.com/tools",
        "go mod vendor",
        "apt-get download jq",
        "cmake --install build --prefix tools",
        "make install DESTDIR=tools",
        // Clusters, and subcommands after global options (#579's review).
        "pip install -qt tools example",
        "pip --cache-dir c download example",
        "curl -sK tools.curlrc",
        "svn --username u checkout https://example.com/svn/tools tools",
        "svn switch https://example.com/svn/tools",
        "hg --cwd tools pull",
        "hg -R tools pull",
        "cargo +nightly vendor tools",
        "go -C tools mod vendor",
        "go work vendor",
        "make install-strip DESTDIR=tools",
        "gh repo fork o/tools --clone",
    ] {
        let command = format!("                {download}\n                sh tools/check.sh\n");
        assert!(one_step(&command).is_some(), "{download}: no warning");
    }
    // Other subcommands write nothing cigen counts.
    for other in [
        "gh release view v1",
        "pip install example",
        "gh pr view 12",
        "cargo install example",
        "go build ./...",
        "http https://example.com/x",
        "cmake --build build",
        "cmake --install build",
        "cmake -S . -B build --prefix tools",
        "make all DESTDIR=tools",
        "make install",
        "curl -s https://example.com/x",
        "svn info",
        // Module downloads go to the module cache, outside the project.
        "go mod download",
        "go mod tidy",
        "gh repo fork o/tools",
    ] {
        let command = format!("                {other}\n                sh tools/check.sh\n");
        assert_eq!(one_step(&command), None, "{other}");
    }
}

/// Steps for `first` (named Write) and then `second` (named Run tests).
fn two_steps(first: &str, second: &str) -> Option<String> {
    let steps = format!(
        "          - run:\n              name: Write\n              command: {first}\n          - run:\n              \
         name: Run tests\n              command: {second}\n"
    );
    always_runs_warning(&fixture("", "", &steps))
}

#[test]
fn a_build_tool_after_an_earlier_step_wrote_its_build_file() {
    for (first, second) in [
        ("printf 'all:' > Makefile", "make"),
        ("printf 'x' > main.go", "go run ."),
        ("printf 'x' > src/gen.rs", "cargo test"),
        ("printf 'x' > Taskfile.yml", "task check"),
    ] {
        assert!(
            two_steps(first, second).is_some(),
            "{first} then {second}: no warning"
        );
    }
    for (first, second) in [
        ("printf 'x' > build.log", "make"),
        ("printf 'x' > notes.md", "go vet ./..."),
    ] {
        assert_eq!(two_steps(first, second), None, "{first} then {second}");
    }
}

#[test]
fn a_fetch_in_an_earlier_step_is_an_unnamed_write() {
    for first in [
        "aria2c -d tools https://example.com/check.sh",
        "svn export https://example.com/svn/t tools",
        "make install DESTDIR=tools",
        // Clusters, and subcommands after global options (#579's review).
        "pip install -qt tools example",
        "pip --cache-dir c download example",
        "curl -sK tools.curlrc",
        "svn --username u checkout https://example.com/svn/tools tools",
        "svn switch https://example.com/svn/tools",
        "hg --cwd tools pull",
        "hg -R tools pull",
        "cargo +nightly vendor tools",
        "go -C tools mod vendor",
        "go work vendor",
        "make install-strip DESTDIR=tools",
        "gh repo fork o/tools --clone",
    ] {
        let said =
            two_steps(first, "sh tools/check.sh").unwrap_or_else(|| panic!("{first}: no warning"));
        assert!(said.contains(UNNAMED), "{first}: {said}");
    }
    assert_eq!(two_steps("make install", "sh tools/check.sh"), None);
}
