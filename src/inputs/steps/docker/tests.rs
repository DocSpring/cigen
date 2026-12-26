use super::{Build, builds};
use crate::inputs::paths::shell_tokens;

/// The builds in `script`, without their tags (`a_build_names_its_tags` reads those).
fn read(script: &str) -> Vec<Build> {
    let mut found = builds(&shell_tokens(script, false));
    for build in &mut found {
        if let Build::Context { tags, .. } = build {
            tags.clear();
        }
    }
    found
}

#[test]
fn a_build_names_its_tags() {
    let tags = |script: &str| match builds(&shell_tokens(script, false)).as_slice() {
        [Build::Context { tags, .. }] => tags.clone(),
        other => panic!("{script}: {other:?}"),
    };
    assert_eq!(tags("docker build ."), Vec::<String>::new());
    assert_eq!(
        tags("docker build -t app -t app:v1 --tag=b/c:2 --tag d -te . "),
        ["app", "app:v1", "b/c:2", "d", "e"]
    );
    assert_eq!(
        tags("docker buildx build --push -t ghcr.io/a/b:1 ."),
        ["ghcr.io/a/b:1"]
    );
    assert_eq!(
        tags("docker build --target test -f ci/Dockerfile ."),
        Vec::<String>::new()
    );
}

fn context(context: &str, file: Option<&str>) -> Build {
    Build::Context {
        context: context.to_string(),
        file: file.map(str::to_string),
        tags: Vec::new(),
        build_args: Default::default(),
        buildkit: false,
    }
}

fn unreadable(script: &str) -> bool {
    matches!(read(script).as_slice(), [Build::Unreadable(_)])
}

#[test]
fn each_way_to_build_gives_its_context() {
    for script in [
        "docker build .",
        "docker build -t app:latest .",
        "docker buildx build --platform linux/amd64 --push -t app .",
        "docker buildx b --load .",
        "docker image build .",
        "docker builder build .",
        "podman build -t app .",
        "sudo -E docker build .",
        "timeout 600 /usr/bin/docker build .",
        "docker --context remote build .",
        "docker buildx --builder ci build .",
        "docker build --build-arg A=1 --label x=y . > build.log 2>&1",
        "docker build --progress=plain --no-cache .",
        "docker build -- .",
    ] {
        let mut expected = context(".", None);
        if let Build::Context { build_args, .. } = &mut expected
            && script.contains("--build-arg")
        {
            build_args.add_arg("A=1");
        }
        if let Build::Context { buildkit, .. } = &mut expected {
            *buildkit = script.starts_with("docker buildx");
        }
        assert_eq!(read(script), [expected], "{script}");
    }
}

#[test]
fn the_dockerfile_is_read_in_every_spelling() {
    for script in [
        "docker build -f img/App.Dockerfile ctx",
        "docker build --file img/App.Dockerfile ctx",
        "docker build --file=img/App.Dockerfile ctx",
        "docker build -fimg/App.Dockerfile ctx",
        "docker build ctx -f img/App.Dockerfile",
    ] {
        assert_eq!(
            read(script),
            [context("ctx", Some("img/App.Dockerfile"))],
            "{script}"
        );
    }
}

#[test]
fn several_commands_give_each_build() {
    assert_eq!(
        read("cd img && docker build -t a . ; docker build -t b other || true"),
        [context(".", None), context("other", None)]
    );
}

#[test]
fn other_docker_commands_are_no_build() {
    for script in [
        "docker run --rm app",
        "docker push app",
        "docker login -u me --password-stdin",
        "docker compose up -d",
        // A compose build's contexts are read with its compose file (`compose.rs`).
        "docker compose build",
        "docker compose up --build",
        "docker-compose build web",
        "echo build .",
        "docker --unknown ps",
    ] {
        assert_eq!(read(script), [], "{script}");
    }
}

#[test]
fn builds_cigen_cannot_read_say_so() {
    for script in [
        "docker buildx bake",
        "docker bake app",
        "docker build",
        "docker build . other",
        "docker build -t app",
        "docker build -qt app .",
        "docker build -f",
        "docker --unknown build .",
        "nerdctl --weird build .",
        "docker buildx build --build-context assets",
        "docker buildx build --build-context",
    ] {
        assert!(unreadable(script), "{script}: {:?}", read(script));
    }
}

#[test]
fn an_option_cigen_reads_as_taking_a_value_never_hides_the_context() {
    // `--provenance` may stand alone: then it eats the context and the build has none.
    assert!(unreadable("docker buildx build --provenance ."));
    // A flag cigen counts as taking no value, given one, leaves two words.
    assert!(unreadable("docker build --pull always ."));
}

#[test]
fn the_command_says_when_it_is_buildkit() {
    let buildkit = |script: &str| match read(script).as_slice() {
        [Build::Context { buildkit, .. }] => *buildkit,
        other => panic!("{script}: {other:?}"),
    };
    assert!(buildkit("docker buildx build ."));
    assert!(buildkit("DOCKER_BUILDKIT=1 docker build ."));
    assert!(buildkit("env DOCKER_BUILDKIT=true docker build ."));
    assert!(!buildkit("docker build ."));
    assert!(!buildkit("DOCKER_BUILDKIT=0 docker build ."));
    assert!(!buildkit("podman buildx build ."));
    assert!(!buildkit("DOCKER_BUILDKIT=1 podman build ."));
}
