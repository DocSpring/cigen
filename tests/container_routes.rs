//! Other routes into a container (#636): a job's `container:` volumes and options, its
//! services' volumes and options, a `docker://` action's arguments, `docker cp`, `nerdctl`, and
//! a `docker run` inside `sh -c`, past each tool's global options and each shell's own. Each hands a container a project file; editing that file must
//! change the job's hash (or leave it unhashable), never leave it the same.

mod support;

use support::container_mounts::{Outcome, hash, write};

/// What editing `ci/test.sh` does to the hash of job `test`, whose body (below `test:`, indented
/// eight spaces) is `body`.
fn outcome(body: &str) -> Outcome {
    outcome_with("", body)
}

/// [`outcome`] with `top` (top-level keys) in the config too.
fn outcome_with(top: &str, body: &str) -> Outcome {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let git = |args: &[&str]| {
        let status = cigen::git::command(root).args(args).status().unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    let config = format!(
        "provider: github\n{top}workflows:\n  ci:\n    skip: planner\n    jobs:\n      test:\n        \
         image: rust:latest\n        inputs: ['src/**']\n{body}"
    );
    write(root, "cigen.yml", &config);
    write(root, "src/lib.rs", "pub fn f() {}\n");
    write(root, "ci/test.sh", "echo one\n");
    git(&["add", "-A"]);
    let before = hash(root);
    if before != hash(root) {
        return Outcome::Unhashable;
    }
    write(root, "ci/test.sh", "echo two\n");
    if before == hash(root) {
        Outcome::Same
    } else {
        Outcome::Changed
    }
}

fn run(command: &str) -> String {
    format!(
        "        steps:\n          - run: '{}'\n",
        command.replace('\'', "''")
    )
}

#[test]
fn a_job_containers_volumes_and_options_are_read() {
    for github in [
        "        github:\n          container:\n            volumes:\n              - ${{ github.workspace }}/ci:/ci\n",
        "        github:\n          container:\n            options: -v ${{ github.workspace }}/ci:/ci\n",
        "        github:\n          services:\n            db:\n              image: postgres\n              volumes:\n                - ${{ github.workspace }}/ci:/docker-entrypoint-initdb.d\n",
        "        github:\n          services:\n            db:\n              image: postgres\n              options: --volume ${{ github.workspace }}/ci:/init\n",
    ] {
        let body = format!("{github}{}", run("echo hi"));
        assert_eq!(outcome(&body), Outcome::Changed, "{github}");
    }
}

#[test]
fn a_docker_action_given_a_workspace_path_reads_it() {
    let body = "        steps:\n          - uses: docker://alpine:3\n            with:\n              args: sh /github/workspace/ci/test.sh\n";
    assert_eq!(outcome(body), Outcome::Changed);
    // `Args` too: GitHub matches inputs in any case (#668).
    assert_eq!(outcome(&body.replace("args:", "Args:")), Outcome::Changed);
}

fn changed(commands: &[&str]) {
    for command in commands {
        assert_eq!(outcome(&run(command)), Outcome::Changed, "{command}");
    }
}

#[test]
fn docker_cp_into_a_container_is_read() {
    changed(&[
        "docker cp ./ci box:/w",
        "docker container cp ci/test.sh box:/t.sh",
        "docker --context default cp ./ci box:/w",
        "podman --remote cp ./ci box:/w",
        // A tar archive on standard input: the file it comes from.
        "docker cp - box:/w < ci/test.sh",
    ]);
    // Standard input from anywhere else can't be placed.
    let command = "tar -c ci | docker cp - box:/w";
    assert_eq!(outcome(&run(command)), Outcome::Unhashable, "{command}");
}

#[test]
fn nerdctl_is_read() {
    changed(&[
        "nerdctl run --rm -v ./ci:/w alpine sh /w/test.sh",
        "nerdctl --namespace k8s.io run --rm -v ./ci:/w alpine sh /w/test.sh",
        "nerdctl cp ./ci box:/w",
    ]);
    // A global option cigen doesn't know may hide the subcommand.
    let command = "nerdctl --weird x run --rm -v ./ci:/w alpine";
    assert_eq!(outcome(&run(command)), Outcome::Unhashable, "{command}");
}

#[test]
fn a_shells_command_is_read() {
    changed(&[
        r#"sh -c "docker run --rm -v ./ci:/w alpine sh /w/test.sh""#,
        r#"bash -c 'docker run --rm -v ./ci:/w alpine sh /w/test.sh'"#,
        "bash -o pipefail -c 'docker run --rm -v ./ci:/w alpine'",
        "bash -eo pipefail -c 'docker run --rm -v ./ci:/w alpine'",
        "bash -euxo pipefail -c 'docker run --rm -v ./ci:/w alpine'",
        "sh -c -- 'docker run --rm -v ./ci:/w alpine'",
    ]);
    // A `cd` inside a substitution moves where `.` is; the strict reader refuses it, so the job
    // always runs.
    let command = "X=$(cd ci && docker run --rm -v .:/w alpine sh /w/test.sh)";
    assert_eq!(outcome(&run(command)), Outcome::Unhashable, "{command}");
}

#[test]
fn routes_that_hand_over_nothing_leave_the_hash() {
    for body in [
        run("docker cp box:/out ./out"),
        run("nerdctl run --rm alpine echo hi"),
        run(r#"sh -c "echo hi""#),
        "        github:\n          container:\n            volumes:\n              - cache:/cache\n        steps:\n          - run: echo hi\n".to_string(),
    ] {
        assert_eq!(outcome(&body), Outcome::Same, "{body}");
    }
}

#[test]
fn a_top_level_service_a_job_names_is_read() {
    let top = "services:\n  db:\n    image: postgres:17\n    volumes:\n      - ${{ github.workspace }}/ci:/init\n";
    let body = format!("        services: [db]\n{}", run("echo hi"));
    assert_eq!(outcome_with(top, &body), Outcome::Changed);
}
