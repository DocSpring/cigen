//! Brace alternatives in a user's glob (#687): `src/{a,b}/**` stands for `src/a/**` and
//! `src/b/**`, as in globset, everywhere a glob reaches git. Before, git's glob pathspecs read
//! the braces as plain characters, so the pattern matched nothing: a job whose inputs used one
//! hashed without those files and skipped when they changed.

mod support;

use cigen_mockci::Outcome;
use support::fixture_repo::FixtureRepo;
use support::planner::{change, run};
use support::skip::{SKIP_STEP, push, simulator};

/// A project with `inputs` (YAML) for its one job, and files under `src/a`, `src/b` and
/// `src/c`.
fn project(inputs: &str, groups: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\n{groups}workflows:\n  ci:\n    jobs:\n      test:\n        \
             image: ubuntu-latest\n        inputs: {inputs}\n        steps:\n          \
             - run: {{ name: Test, command: sh src/a/test.sh }}\n"
        ),
    )
    .write("src/a/test.sh", "echo a\n")
    .write("src/b/lib.sh", "echo b\n")
    .write("src/c/other.sh", "echo c\n");
    repo.commit("project");
    repo
}

fn hash(repo: &FixtureRepo) -> String {
    let output = (support::cigen().current_dir(repo.path()))
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Whether changing `path` changes the job's hash.
fn counts(repo: &FixtureRepo, path: &str) -> bool {
    let before = hash(repo);
    change(repo, path, "echo changed\n");
    before != hash(repo)
}

#[test]
fn an_include_counts_each_alternative() {
    for inputs in [
        "['src/{a,b}/**']",
        "['src/{a,b}']",
        "['/src/{b,x}/*.sh', 'src/a/**']",
        r"['src/{x\,y,b}/**']",
    ] {
        assert!(counts(&project(inputs, ""), "src/b/lib.sh"), "{inputs}");
        assert!(!counts(&project(inputs, ""), "src/c/other.sh"), "{inputs}");
    }
}

#[test]
fn an_input_group_counts_each_alternative() {
    let groups = "input_groups:\n  code: ['src/{a,b}/**']\n";
    assert!(counts(&project("['@code']", groups), "src/b/lib.sh"));
    let groups = "input_groups:\n  code: { include: ['src/**'], exclude: ['src/{b,c}/**'] }\n";
    assert!(counts(&project("['@code']", groups), "src/a/test.sh"));
    assert!(!counts(&project("['@code']", groups), "src/c/other.sh"));
}

#[test]
fn an_exclude_removes_each_alternative() {
    let inputs = "{ include: ['src/**'], exclude: ['src/{b,c}/**'] }";
    assert!(!counts(&project(inputs, ""), "src/c/other.sh"));
    assert!(!counts(&project(inputs, ""), "src/b/lib.sh"));
    assert!(counts(&project(inputs, ""), "src/a/test.sh"));
}

#[test]
fn hash_pattern_counts_each_alternative() {
    let repo = project("['src/**']", "");
    let pattern = || {
        let output = (support::cigen().current_dir(repo.path()))
            .args(["hash", "--pattern", "src/{a,b}/**"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        output.stdout
    };
    let before = pattern();
    change(&repo, "src/b/lib.sh", "echo changed\n");
    assert_ne!(before, pattern());
}

#[test]
fn starlark_repo_glob_lists_each_alternative() {
    let repo = project("['src/**']", "");
    repo.write(
        ".cigen/files.star",
        "for path in repo.glob(\"src/{b,c}/*.sh\"):\n    \
         cigen.job(\"ci\", \"run-\" + path.split(\"/\")[1], image = \"x\", steps = [{\"run\": \"sh \" + path}])\n",
    );
    repo.commit("star");
    let output = (support::cigen().current_dir(repo.path()))
        .args(["expand", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let config: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let jobs: Vec<&String> = config["workflows"]["ci"]["jobs"]
        .as_object()
        .unwrap()
        .keys()
        .collect();
    assert_eq!(jobs, ["run-b", "run-c", "test"]);
}

#[test]
fn braces_cigen_cant_read_are_refused() {
    for (inputs, says) in [
        ("['src/{a,{b,c}}/**']", "inside another"),
        ("['src/{a/**']", "no `}` closes"),
        (
            "['{a,b}{a,b}{a,b}{a,b}{a,b}{a,b}{a,b}{a,b}{a,b}{a,b}{a,b}']",
            "more than 1024 patterns",
        ),
    ] {
        let repo = project(inputs, "");
        let output = (support::cigen().current_dir(repo.path()))
            .arg("validate")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stderr).to_string()
            + &String::from_utf8_lossy(&output.stdout);
        assert!(
            !output.status.success() && text.contains(says),
            "{inputs}: {text}"
        );
    }
}

/// A file with braces in its name (`paths/pets_{petId}.yaml`), named as written, matched before
/// braces were expanded. It matches nothing now, so it's refused, with the escape to write.
#[test]
fn a_file_named_with_braces_is_refused_with_its_escape() {
    for inputs in ["['lit/{x}.txt']", "['lit/*{x}.txt']"] {
        let repo = project(inputs, "");
        repo.write("lit/{x}.txt", "x\n");
        repo.commit("lit");
        for args in [&["validate"][..], &["hash", "--job", "test"]] {
            let output = (support::cigen().current_dir(repo.path()))
                .args(args)
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&output.stderr);
            assert!(!output.status.success(), "{inputs} {args:?}: {text}");
            assert!(
                text.contains(r"`lit/{x}.txt` has its braces"),
                "{inputs}: {text}"
            );
        }
    }
    let repo = project(r"['lit/\{x\}.txt']", "");
    repo.write("lit/{x}.txt", "x\n");
    repo.commit("lit");
    assert!(counts(&repo, "lit/{x}.txt"));
}

/// In CI: a push that changes a file under the second alternative runs the job; one that
/// changes a file under neither skips it.
#[test]
fn in_ci_a_change_under_the_second_alternative_runs_the_job() {
    let repo = project("['src/{a,b}/**']", "");
    repo.generate();
    let mut sim = simulator(&repo);
    let first = repo.commit("generate");
    let ran = |report: &cigen_mockci::RunReport| {
        let test = report.job("test");
        test.steps
            .iter()
            .any(|step| step.name == "Test" && step.outcome != Outcome::Skipped)
    };
    assert!(ran(&run(&mut sim, &push(&first))));

    let other = change(&repo, "src/c/other.sh", "echo c2\n");
    let skipped = run(&mut sim, &push(&other));
    assert!(
        !ran(&skipped) && skipped.job("test").ran(SKIP_STEP),
        "{skipped}"
    );

    let second = change(&repo, "src/b/lib.sh", "echo b2\n");
    let report = run(&mut sim, &push(&second));
    assert!(
        ran(&report),
        "a change under src/b skipped the job\n{report}"
    );
}
