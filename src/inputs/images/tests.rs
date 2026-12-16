use super::*;
use crate::hashing::floating::{ImageContext, with_image_context};

fn job(yaml: &str) -> Job {
    serde_yaml::from_str(yaml).unwrap()
}

fn config(services: &str) -> CigenConfig {
    CigenConfig {
        services: serde_yaml::from_str(services).unwrap(),
        ..Default::default()
    }
}

fn channels(pins: &[FloatingPin]) -> Vec<(String, String)> {
    pins.iter()
        .map(|pin| (pin.toolchain.clone(), pin.channel.clone()))
        .collect()
}

fn image(reference: &str) -> (String, String) {
    ("image".to_string(), reference.to_string())
}

#[test]
fn every_image_a_job_runs_in_or_beside_is_a_pin() {
    let job = job(
        "image: rust:latest\nservices: [db]\ngithub:\n  services:\n    cache: { image: 'redis:7' }\ncircleci:\n  docker:\n    - image: cimg/base:current\n",
    );
    let pins = pins(&config("db: { image: 'postgres:17' }"), "test", &job);
    assert_eq!(
        channels(&pins),
        [
            image("cimg/base:current"),
            image("postgres:17"),
            image("redis:7"),
            image("rust:latest"),
        ]
    );
}

#[test]
fn a_runner_label_isnt_an_image_and_a_container_block_is() {
    assert!(pins(&config("{}"), "t", &job("image: ubuntu-latest")).is_empty());
    assert!(pins(&config("{}"), "t", &job("image: '${{ matrix.os }}'")).is_empty());
    let pins = pins(
        &config("{}"),
        "t",
        &job("image: ubuntu-latest\ngithub:\n  container: { image: 'node:22' }\n"),
    );
    assert_eq!(channels(&pins), [image("node:22")]);
}

#[test]
fn a_matrix_expression_is_filled_in_from_the_entry() {
    let job = job("image: ubuntu-latest\ngithub:\n  container: '${{ matrix.image }}'\n");
    let entry = serde_json::json!({ "image": "rust:1.90" })
        .as_object()
        .cloned();
    let context = ImageContext {
        github_entry: entry,
        ..Default::default()
    };
    let filled = with_image_context(context, || pins(&config("{}"), "t", &job));
    assert_eq!(channels(&filled), [image("rust:1.90")]);

    // Without the entry, the job can't know which image it runs.
    let without = pins(&config("{}"), "t", &job);
    assert_eq!(without[0].toolchain, "unhashable");
    assert!(
        without[0].channel.contains("no matrix entry"),
        "{:?}",
        without
    );
}

#[test]
fn any_other_expression_makes_the_job_run_every_time() {
    for expression in [
        "${{ vars.IMAGE }}",
        "${{ inputs.image }}",
        "rust:${{ env.TAG }}",
    ] {
        let job = job(&format!(
            "image: ubuntu-latest\ngithub:\n  container: {{ image: '{expression}' }}\n"
        ));
        let pins = pins(&config("{}"), "test", &job);
        assert_eq!(pins.len(), 1, "{expression}");
        assert_eq!(pins[0].toolchain, "unhashable", "{expression}");
        assert!(
            pins[0].channel.contains("a value outside the config"),
            "{}",
            pins[0].channel
        );
    }
}

#[test]
fn a_circleci_pipeline_value_is_filled_in_from_the_values_the_job_uses() {
    let job = job(
        "image: 'cimg/ruby:<< pipeline.parameters.ruby >>'\ncircleci:\n  docker:\n    - image: 'postgres:<<pipeline.parameters.pg>>'\n",
    );
    let context = ImageContext {
        pipeline: [
            ("pipeline.parameters.pg".to_string(), "16".to_string()),
            ("pipeline.parameters.ruby".to_string(), "3.4.1".to_string()),
        ]
        .into(),
        ..Default::default()
    };
    let filled = with_image_context(context, || pins(&config("{}"), "t", &job));
    assert_eq!(
        channels(&filled),
        [image("cimg/ruby:3.4.1"), image("postgres:16")]
    );
}

#[test]
fn a_pipeline_value_the_hash_wasnt_given_makes_the_job_run_every_time() {
    for reference in [
        "postgres:<< pipeline.parameters.pg >>",
        "postgres:<< parameters.pg >>",
        "postgres:<< pipeline.parameters.pg",
    ] {
        let job = job(&format!(
            "image: ubuntu-latest\ncircleci:\n  docker:\n    - image: '{reference}'\n"
        ));
        let pins = pins(&config("{}"), "t", &job);
        assert_eq!(pins.len(), 1, "{reference}");
        assert_eq!(pins[0].toolchain, "unhashable", "{reference}");
    }
}

/// A `}}` inside a string literal doesn't end the expression: cigen reads it whole, and says so.
#[test]
fn an_expression_with_braces_in_a_literal_is_read_whole() {
    let job =
        job("image: ubuntu-latest\ngithub:\n  container: \"${{ format('{0}}}', matrix.tag) }}\"\n");
    let pins = pins(&config("{}"), "t", &job);
    assert_eq!(pins[0].toolchain, "unhashable");
    assert!(
        pins[0]
            .channel
            .contains("comes from `${{ format('{0}}}', matrix.tag) }}`"),
        "{}",
        pins[0].channel
    );
}

/// A step's image made of a command input's value (#806) is filled in with what the command
/// printed, and looked up as written once filled.
#[test]
fn a_command_inputs_value_fills_an_image_reference() {
    let context = |value: Option<&str>| ImageContext {
        commands: [("BASE_TAG".to_string(), value.map(str::to_string))].into(),
        ..Default::default()
    };
    let pin =
        |value, reference: &str| with_image_context(context(value), || super::pin("t", reference));
    assert_eq!(
        channels(&[pin(Some("v3"), "example/ci:base-${BASE_TAG}")]),
        [image("example/ci:base-v3")]
    );
    // `${{ }}` is GitHub's, not a command input.
    assert!(super::fill_in_commands("ci:${{ matrix.v }}", &context(None).commands).is_ok());
    // A command not run leaves the reference as written.
    assert_eq!(
        channels(&[pin(None, "example/ci:${BASE_TAG}")]),
        [image("example/ci:${BASE_TAG}")]
    );
    assert!(super::fill_in_commands("ci:${OTHER}", &context(Some("v3")).commands).is_err());
}
