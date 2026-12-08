//! A test that installs cigen into a mockci runner (`release_url()`) gives it every network
//! stand-in, the registry's above all (`CIGEN_IMAGE_DIGESTS`). Without it each `cigen hash` in a
//! job resolves a floating image tag (`cimg/base:current`) live: a lookup that times out under
//! load, or a tag that moves between two pipelines, changes the hash, and a job meant to skip
//! runs (#459). `support::skip::simulator` sets them all.

use std::path::Path;

/// Whether `text` (a test file) builds its own simulator, installs cigen into it and leaves the
/// registry live.
fn leaves_the_registry_live(text: &str) -> bool {
    text.contains("Simulator::new(")
        && text.contains("release_url()")
        && !text.contains("CIGEN_IMAGE_DIGESTS")
}

#[test]
fn every_simulator_that_installs_cigen_has_the_registry_stand_in() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut live: Vec<String> = std::fs::read_dir(&tests)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .filter(|path| leaves_the_registry_live(&std::fs::read_to_string(path).unwrap()))
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    live.sort();
    assert!(
        live.is_empty(),
        "these build a simulator that installs cigen with the registry live; use \
         `support::skip::simulator`, or set `CIGEN_IMAGE_DIGESTS` and the other stand-ins: {live:?}"
    );
}

#[test]
fn the_check_tells_a_live_registry_from_a_stand_in() {
    let own = "let mut sim = Simulator::new(repo.path()).unwrap();\n\
        sim.runner_env(\"CIGEN_RELEASE_URL\", &support::release::release_url());\n";
    assert!(leaves_the_registry_live(own));
    let with =
        format!("{own}sim.runner_env(\"CIGEN_IMAGE_DIGESTS\", &support::image_digests_url());\n");
    assert!(!leaves_the_registry_live(&with));
    assert!(!leaves_the_registry_live(
        "let mut sim = support::skip::simulator(&repo);\n"
    ));
}
