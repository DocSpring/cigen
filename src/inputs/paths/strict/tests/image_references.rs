//! `docker push`, `pull`, `tag` and `manifest inspect` take image references, so a quoted value
//! cigen can't see may stand as one (#806). None of their options cigen knows names a file or a
//! directory. Every other docker command stays refused with such a value: `run`, `exec` and `cp`
//! take a working directory or a path. A pull or tag gives the job an image cigen can't see under
//! a name a later run may read: the walk makes the job always run then
//! (`steps/docker/later_use.rs`, `tests/unseen_image_pulls.rs`), not this grammar.

use super::{moves, refused};

#[test]
fn an_image_reference_cigen_cant_see_is_read_where_it_only_moves_an_image() {
    for text in [
        "docker push \"$CIGEN_IMAGE\"",
        "docker build -t \"$IMG\" docker/ci && docker push \"$IMG\"",
        "docker push --quiet \"$IMG\"",
        "docker image push \"$IMG\"",
        "podman push \"$IMG\"",
        "docker pull \"$IMG\" && docker tag \"$IMG\" app:test && docker run --rm app:test make test",
        "docker tag \"$X\" localimg",
        "docker image tag \"$SRC\" \"$DST\"",
        "docker manifest inspect \"$IMG\"",
    ] {
        let text = format!("cd a; {text}");
        assert_eq!(refused(&text), None, "{text}: {:?}", moves(&text));
    }
}

#[test]
fn every_other_use_of_such_a_value_is_still_refused() {
    for text in [
        "docker run -w \"$X\" img",
        // The image a run starts is read by the docker walk, which refuses one it can't see
        // (#933): an option's unseen value before it is still refused here.
        "docker run --env-file \"$F\" img",
        "docker run \"$IMAGE\" sh \"$SCRIPT\"",
        "docker exec -w \"$X\" box ls",
        "docker cp \"$SRC\" box:/x",
        "docker pull --platform \"$P\" img",
        "docker --config \"$D\" pull img",
        "podman push --digestfile \"$F\" img",
        // Unquoted, it splits into words cigen can't see.
        "docker push $IMG",
        "docker $SUB \"$IMG\"",
    ] {
        let text = format!("cd a; {text}");
        assert!(
            refused(&text).is_some(),
            "{text} was read: {:?}",
            moves(&text)
        );
    }
}
