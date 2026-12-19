use super::{RunImage, run_images};
use crate::inputs::paths::shell_tokens;

fn read(script: &str) -> Vec<RunImage> {
    run_images(&shell_tokens(script, false))
}

fn image(reference: &str) -> RunImage {
    RunImage::Reference(reference.to_string())
}

fn unreadable(script: &str) -> bool {
    matches!(read(script).as_slice(), [RunImage::Unreadable(_)])
}

#[test]
fn each_way_to_start_a_container_gives_its_image() {
    for script in [
        "docker run example/ci:latest make test",
        "docker run --rm -it example/ci:latest make test",
        "docker run --rm -dit example/ci:latest sleep 600",
        "docker run -e A=1 --env B=2 --name n -w /w -v ./app:/w example/ci:latest make",
        "docker run --env=A=1 --name=n example/ci:latest",
        "docker run --entrypoint sh example/ci:latest -c 'make test'",
        "docker run --sig-proxy=false --pull always example/ci:latest",
        "docker run -p 8080:80 -u 1000 -m 1g --cpus 2 example/ci:latest",
        "docker run --platform linux/amd64 --network host example/ci:latest",
        "docker run -- example/ci:latest make",
        "docker create example/ci:latest",
        "docker container run --rm example/ci:latest",
        "docker container create example/ci:latest",
        "podman run --rm example/ci:latest",
        "sudo -E docker run example/ci:latest",
        "timeout 600 /usr/bin/docker run example/ci:latest",
        "docker --context remote run example/ci:latest",
        "docker run --rm example/ci:latest > out.log 2>&1",
    ] {
        assert_eq!(read(script), [image("example/ci:latest")], "{script}");
    }
}

#[test]
fn every_container_a_script_starts_is_read() {
    assert_eq!(
        read("docker run a/one:1 make; docker run a/two:2 make && docker create a/three:3"),
        [image("a/one:1"), image("a/two:2"), image("a/three:3")]
    );
}

#[test]
fn a_digest_reference_is_read_as_written() {
    let pinned = format!("example/ci@sha256:{}", "a".repeat(64));
    assert_eq!(read(&format!("docker run {pinned} make")), [image(&pinned)]);
}

/// A command that starts no container names no image to hash: `pull`, `tag` and `push` only
/// fetch or publish, and `exec` runs in a container an earlier `run` started.
#[test]
fn commands_that_start_no_container_name_no_image() {
    for script in [
        "docker pull example/ci:latest",
        "docker tag example/ci:latest example/ci:v1",
        "docker push example/ci:v1",
        "docker manifest inspect example/ci:latest",
        "docker exec ci make test",
        "docker build -t example/ci:latest .",
    ] {
        assert_eq!(read(script), [], "{script}");
    }
}

/// An option cigen doesn't know may or may not take a value, so the image could be the word
/// after it or the one after that: hashing the wrong one would leave the image out.
#[test]
fn an_option_cigen_doesnt_know_stops_the_reading() {
    for script in [
        "docker run --some-new-flag example/ci:latest make",
        "docker run -Z example/ci:latest make",
        "docker run -itZ example/ci:latest make",
        "podman run --replace-all example/ci:latest make",
    ] {
        assert!(unreadable(script), "{script}");
    }
}

#[test]
fn a_run_with_no_image_is_unreadable() {
    assert!(unreadable("docker run --rm"));
    assert!(unreadable("docker run --name"));
}

/// A reference cigen can't see the whole of is returned as written: the walk refuses it.
#[test]
fn a_reference_with_a_variable_is_returned_for_the_walk_to_refuse() {
    let found = read(r#"docker run "example/ci:${TAG}" make"#);
    assert!(
        matches!(found.as_slice(), [RunImage::Reference(reference)] if !super::is_literal(reference)),
        "{found:?}"
    );
    assert!(super::is_literal("example/ci:latest"));
    assert!(!super::is_literal("example/ci:$TAG"));
    assert!(!super::is_literal("`cat tag`"));
}

/// #933: a run of a tag a build gave in the same words, when nothing between them may set
/// the tag's variables.
#[test]
fn an_unseen_tag_holds_while_nothing_sets_its_variables() {
    use super::unseen_tag_holds;
    let between = |commands: &[&[&'static str]]| -> Vec<Vec<&'static str>> {
        commands.iter().map(|words| words.to_vec()).collect()
    };
    assert!(unseen_tag_holds("a:${H}", &[]));
    assert!(unseen_tag_holds(
        "a:$H-x",
        &between(&[&["echo", "$H", "${H}"]])
    ));
    assert!(unseen_tag_holds(
        "a:${H}",
        &between(&[&["echo", "HOME", "XH"]])
    ));
    for setting in [
        &["H=b"][..],
        &["export", "H=b"],
        &["read", "H"],
        &["unset", "H"],
        &["printf", "-v", "H", "x"],
    ] {
        assert!(
            !unseen_tag_holds("a:${H}", &between(&[setting])),
            "{setting:?}"
        );
    }
    // Anything but plain expansions isn't read.
    for reference in [
        "a:${H:-x}",
        "a:$(git rev-parse HEAD)",
        "a:${1}",
        "a:$",
        "a:${H",
    ] {
        assert!(!unseen_tag_holds(reference, &[]), "{reference}");
    }
}
