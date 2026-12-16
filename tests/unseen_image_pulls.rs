//! A pull, tag, push or inspection by an image reference cigen can't see (#806): a registry names
//! no file or script, so the strict reader accepts one there. A pull or tag by such a reference
//! changes what a later run may start without the hash seeing it, so anything later in the job
//! that may run an image makes the job always run, and strict reading refuses it.

mod support;

use support::container_mounts::{repo_for, write};
use support::image_digests::{Moved, when_moves};

/// A job's steps, each one `run:` text, and the files it needs.
type Case<'a> = (&'a [&'a str], &'a [(&'a str, &'a str)]);

/// Whether `cigen validate` passes in `dir`, and what it printed.
fn validate(dir: &tempfile::TempDir) -> (bool, String) {
    let output = support::cigen()
        .current_dir(dir.path())
        .arg("validate")
        .output()
        .unwrap();
    let printed = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    (output.status.success(), printed)
}

/// A job whose steps are `steps`, each one `run:` text, with `files` written and added.
fn job(steps: &[&str], files: &[(&str, &str)]) -> tempfile::TempDir {
    job_with("inputs: ['src/**']", steps, files)
}

/// [`job`] with the job's `inputs:` line, and `steps` YAML when one starts with `- `.
fn job_with(inputs: &str, steps: &[&str], files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = repo_for("true", "github");
    let steps: String = (steps.iter())
        .map(|step| match step.strip_prefix("- ") {
            Some(yaml) => format!("          - {yaml}\n"),
            None => format!("          - run: '{}'\n", step.replace('\'', "''")),
        })
        .collect();
    write(
        dir.path(),
        "cigen.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      test:\n        \
             image: rust:latest\n        {inputs}\n        steps:\n{steps}"
        ),
    );
    for (path, text) in files {
        write(dir.path(), path, text);
    }
    let status = cigen::git::command(dir.path())
        .args(["add", "-A"])
        .status()
        .unwrap();
    assert!(status.success());
    dir
}

#[test]
fn an_unseen_reference_reads_where_it_only_moves_an_image() {
    for command in [
        r#"docker pull "example/ci:${X}""#,
        r#"docker tag "example/ci:${X}" "example/base:${X}""#,
        r#"docker push "example/base:${X}""#,
        r#"docker manifest inspect "example/ci:${X}""#,
        r#"podman image pull --platform linux/amd64 "example/ci:$X""#,
        r#"docker pull "example/ci:${X}" && docker push "example/ci:${X}""#,
    ] {
        let dir = repo_for(command, "github");
        let (passed, printed) = validate(&dir);
        assert!(passed, "{command}: {printed}");
        assert_eq!(
            when_moves(&dir, "example/ci:latest"),
            Moved::Same,
            "{command}"
        );
    }
}

#[test]
fn an_unseen_value_elsewhere_on_those_commands_is_refused() {
    for command in [
        // `--config` names a config whose credential helpers docker runs.
        r#"docker --config "$DIR" pull example/ci:1"#,
        r#"docker pull --platform "$P" example/ci:1"#,
        // An option cigen doesn't know may take a value it would read as the reference.
        r#"docker pull --authfile x "example/ci:$X""#,
        // Outside quotes, bash splits the value into words, options among them.
        "docker pull example/ci:$X",
        r#"docker run "$IMAGE" make test"#,
    ] {
        let (passed, printed) = validate(&repo_for(command, "github"));
        assert!(!passed, "{command}: {printed}");
    }
}

/// After an unseen pull, anything that may run an image runs one the hash doesn't cover.
#[test]
fn a_later_use_of_an_unseen_pull_always_runs() {
    let cases: &[Case] = &[
        (
            &[
                r#"docker pull "ci:${X}"; docker tag "ci:${X}" base:latest; docker run base:latest make test"#,
            ],
            &[],
        ),
        (&[r#"docker pull "ci:${X}"; docker build -t app app"#], &[]),
        (
            &[r#"docker pull "ci:${X}"; docker compose up -d"#],
            &[("compose.yaml", "services: {}\n")],
        ),
        (
            &[r#"docker pull "ci:${X}"; docker exec box make test"#],
            &[],
        ),
        (
            &[r#"docker tag ci:1 "$NAME"; docker run base:latest make test"#],
            &[],
        ),
        // A later step, by its raw text.
        (
            &[
                r#"docker pull "ci:${X}""#,
                "docker run --rm base:latest make test",
            ],
            &[],
        ),
    ];
    assert_always_runs(cases);
}

/// A later command whose text names no container tool may run a file that does: an unseen pull
/// then `sh ci/run.sh`, where the script runs `docker run base:latest`.
#[test]
fn a_later_script_that_runs_a_container_always_runs() {
    let run = ("ci/run.sh", "docker run --rm base:latest make test\n");
    let cases: &[Case] = &[
        (&[r#"docker pull "ci:${X}"; sh ci/run.sh"#], &[run]),
        (&[r#"docker pull "ci:${X}""#, "sh ci/run.sh"], &[run]),
        (
            &[r#"docker pull "ci:${X}""#, "make test"],
            &[("Makefile", "test:\n\tdocker run base make test\n")],
        ),
    ];
    assert_always_runs(cases);
}

/// Each job of `cases` (its steps and files) always runs, and strict reading refuses it. A
/// refusal a `uses:` step's origin carries is a warning (`trust_inputs` may set it aside): the
/// job still always runs.
fn assert_always_runs(cases: &[Case]) {
    for (steps, files) in cases {
        let dir = job(steps, files);
        assert_eq!(
            when_moves(&dir, "example/ci:latest"),
            Moved::Unhashable,
            "{steps:?}"
        );
        let (passed, printed) = validate(&dir);
        let uses = steps.iter().any(|step| step.contains("uses:"));
        assert!(uses || !passed, "{steps:?}: {printed}");
        assert!(
            printed.contains("an image pulled by a reference cigen can't see"),
            "{printed}"
        );
    }
}

/// What may run an image can't be listed, so after an unseen pull anything but another pull,
/// push, tag or inspection, or a literal `echo`, `printf`, `true` or `:`, makes the job always
/// run: a test suite that reaches the engine through a library names no container tool.
#[test]
fn anything_after_an_unseen_pull_but_a_harmless_command_always_runs() {
    let cases: &[Case] = &[
        // testcontainers or the Docker SDK, from a test suite.
        (&[r#"docker pull "$TEST_IMAGE""#, "pytest"], &[]),
        (&[r#"docker pull "$TEST_IMAGE"; pytest"#], &[]),
        (&[r#"docker pull "$TEST_IMAGE""#, "sh ci/test.sh"], &[]),
        (&[r#"docker pull "$TEST_IMAGE"; echo "$(pytest)""#], &[]),
        (
            &[
                r#"docker pull "$TEST_IMAGE""#,
                "- {uses: actions/setup-python@v5}",
            ],
            &[],
        ),
        // An earlier action's post step runs at the end of the job.
        (
            &[
                "- {uses: example/service-action@v1}",
                r#"docker pull "$TEST_IMAGE""#,
            ],
            &[],
        ),
        // A process started before the pull may still be running.
        (&[r#"./ci/watch.sh & docker pull "$TEST_IMAGE""#], &[]),
    ];
    assert_always_runs(cases);
}

/// A pull followed only by pulls, pushes, tags, inspections and literal prints, in its step or
/// later ones, or by nothing, leaves the hash as it was.
#[test]
fn an_unseen_pull_nothing_runs_keeps_the_hash() {
    for steps in [
        &[r#"docker pull "ci:${X}" && docker push "ci:${X}""#][..],
        &[
            r#"docker pull "ci:${X}""#,
            r#"docker push "ci:${X}"; echo pushed"#,
        ],
        &[r#"docker pull "ci:${X}"; echo done"#, "true"],
        // A use before the pull runs the registry's image, which the hash covers.
        &[
            r#"docker run --rm example/ci:latest make test"#,
            r#"docker pull "ci:${X}""#,
        ],
    ] {
        let dir = job(steps, &[]);
        let (passed, printed) = validate(&dir);
        assert!(passed, "{steps:?}: {printed}");
        assert_ne!(
            when_moves(&dir, "example/ci:latest"),
            Moved::Unhashable,
            "{steps:?}"
        );
    }
}

/// The job's inputs with `BASE_TAG`, a command input.
const BASE_TAG: &str = "inputs: ['src/**', {command: 'cat tag.txt', name: BASE_TAG}]";

/// A job with `BASE_TAG` and `steps`, where the command prints `v1`.
fn tagged(steps: &[&str]) -> tempfile::TempDir {
    let dir = job_with(BASE_TAG, steps, &[]);
    prints(&dir, "v1");
    dir
}

/// Makes `BASE_TAG`'s command print `output` (`support::image_digests::hash_with`).
fn prints(dir: &tempfile::TempDir, output: &str) {
    let outputs = serde_json::json!({ "cat tag.txt": format!("{output}\n") });
    std::fs::write(
        dir.path().join(".git/command-outputs.json"),
        outputs.to_string(),
    )
    .unwrap();
}

/// A command input's variable in an image reference is filled in with the command's output when
/// the job is hashed, and the image looked up: the job reruns when the image behind the same
/// output moves.
#[test]
fn a_command_inputs_value_in_an_image_reference_is_looked_up() {
    for steps in [
        &[
            r#"docker pull "example/ci:base-${BASE_TAG}"; docker run --rm "example/ci:base-${BASE_TAG}" make test"#,
        ][..],
        &[
            r#"docker pull "example/ci:base-$BASE_TAG""#,
            r#"docker run --rm "example/ci:base-$BASE_TAG" make test"#,
        ],
        // A tag from it: the run follows the tag to the filled-in image.
        &[
            r#"docker pull "example/ci:base-${BASE_TAG}"; docker tag "example/ci:base-${BASE_TAG}" base:latest; docker run base:latest make test"#,
        ],
    ] {
        let dir = tagged(steps);
        let (passed, printed) = validate(&dir);
        assert!(passed, "{steps:?}: {printed}");
        assert_eq!(
            when_moves(&dir, "example/ci:base-v1"),
            Moved::Reruns,
            "{steps:?}"
        );
        assert_eq!(
            when_moves(&dir, "example/ci:base-v2"),
            Moved::Same,
            "{steps:?}"
        );
        // Another output names another image.
        prints(&dir, "v2");
        assert_eq!(
            when_moves(&dir, "example/ci:base-v2"),
            Moved::Reruns,
            "{steps:?}"
        );
    }
}

/// A build passes a command input's value to its Dockerfile with `--build-arg`, and a `FROM` reads
/// it through a global `ARG` (#808's reader): the `FROM` is filled in and looked up too.
#[test]
fn a_command_inputs_value_reaches_a_from_through_a_build_arg() {
    let dir = job_with(
        BASE_TAG,
        &[
            r#"docker pull "example/ci:base-${BASE_TAG}" && docker build --build-arg "PARENT=${BASE_TAG}" app"#,
        ],
        &[(
            "app/Dockerfile",
            "ARG PARENT\nFROM example/ci:base-${PARENT}\nRUN make\n",
        )],
    );
    prints(&dir, "v1");
    let (passed, printed) = validate(&dir);
    assert!(passed, "{printed}");
    assert_eq!(when_moves(&dir, "example/ci:base-v1"), Moved::Reruns);
    assert_eq!(when_moves(&dir, "example/ci:base-v2"), Moved::Same);
    prints(&dir, "v2");
    assert_eq!(when_moves(&dir, "example/ci:base-v2"), Moved::Reruns);
}

/// A variable the step may set again isn't the command's output, and one in a path or an option
/// may name a file: each stays unseen.
#[test]
fn a_command_inputs_variable_the_step_may_change_is_unseen() {
    for steps in [
        &[r#"BASE_TAG=v9; docker run --rm "example/ci:$BASE_TAG" make test"#][..],
        &["- {run: 'docker run --rm \"example/ci:$BASE_TAG\" make test', env: {BASE_TAG: v9}}"],
        &[
            r#"echo "BASE_TAG=v9" >> "$GITHUB_ENV""#,
            r#"docker run --rm "example/ci:$BASE_TAG" make test"#,
        ],
        &[r#"docker run --rm -v "$BASE_TAG:/x" example/ci:1 make test"#],
        &[r#"docker run --rm "example/ci:${BASE_TAG:-v1}" make test"#],
        // The step may set it where its text doesn't show.
        &[r#". ./ci/env.sh; docker run --rm "example/ci:$BASE_TAG" make test"#],
        &[r#"eval "$SETUP"; docker run --rm "example/ci:$BASE_TAG" make test"#],
        &[r#"set -a; docker run --rm "example/ci:$BASE_TAG" make test"#],
        &[r#"setup() { :; }; setup; docker run --rm "example/ci:$BASE_TAG" make test"#],
        // Only a build arg's value counts: `-f` names a file.
        &[r#"docker build -f "$BASE_TAG" app"#],
    ] {
        let dir = tagged(steps);
        let (passed, printed) = validate(&dir);
        assert!(!passed, "{steps:?}: {printed}");
    }
}

/// The later step that uses an unseen pull, trusted: `build.sh` runs `docker build`.
const TRUSTED_BUILD: &str = "- { run: ./build.sh, trust_inputs: 'build.sh (an input) builds FROM the pulled base, whose tag src/ covers.' }";
const BUILD_SH: (&str, &str) = ("build.sh", "#!/bin/sh\ndocker build -t app .\n");
const PULL: &str = r#"docker pull "ci:${X}""#;

/// `cigen explain test` in `dir`.
fn explain(dir: &tempfile::TempDir) -> String {
    let output = support::cigen()
        .current_dir(dir.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).to_string() + &String::from_utf8_lossy(&output.stderr)
}

/// #857: `trust_inputs` on the step that uses an unseen pull covers that use, so the job keeps
/// its hash, and `cigen explain` lists the refusal, naming the step's command. Without it, the job
/// always runs.
#[test]
fn a_trusted_later_use_keeps_the_hash() {
    let inputs = "inputs: ['src/**', 'build.sh']";
    let dir = job_with(inputs, &[PULL, TRUSTED_BUILD], &[BUILD_SH]);
    assert_ne!(when_moves(&dir, "example/ci:latest"), Moved::Unhashable);
    let (passed, printed) = validate(&dir);
    assert!(passed, "{printed}");
    let explained = explain(&dir);
    assert!(!explained.contains("never skips"), "{explained}");
    assert!(
        explained.contains("refused: `docker pull ci:${X}`, an image pulled by a reference cigen can't see, then `./build.sh`"),
        "{explained}"
    );

    let dir = job_with(inputs, &[PULL, "./build.sh"], &[BUILD_SH]);
    assert_eq!(when_moves(&dir, "example/ci:latest"), Moved::Unhashable);
    let (passed, printed) = validate(&dir);
    assert!(!passed, "{printed}");
}

/// A trusted step excuses only its own use: an untrusted step or an action after the pull still
/// makes the job always run.
#[test]
fn a_trusted_later_use_excuses_only_its_own_step() {
    let inputs = "inputs: ['src/**', 'build.sh']";
    for later in [
        "docker run --rm base:latest make test",
        "- uses: actions/upload-artifact@v4",
    ] {
        let dir = job_with(inputs, &[PULL, TRUSTED_BUILD, later], &[BUILD_SH]);
        assert_eq!(
            when_moves(&dir, "example/ci:latest"),
            Moved::Unhashable,
            "{later}"
        );
    }
}

/// A trusted run step is read command by command like any other: a trusted `echo` after an unseen
/// pull is harmless, so nothing in it is refused, even as `a step` cigen can't read.
#[test]
fn a_trusted_harmless_step_is_read_as_a_run_step() {
    let echo = "- { run: echo done, trust_inputs: 'Prints a line.' }";
    let dir = job(&[PULL, echo], &[]);
    let explained = explain(&dir);
    assert!(!explained.contains("which may run it"), "{explained}");
}
