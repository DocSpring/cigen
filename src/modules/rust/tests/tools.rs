use super::*;
use crate::schema::Step;

fn hashed(params: &str, dir: &TempDir) -> Box<dyn Module> {
    let params: Mapping = serde_yaml::from_str(params).unwrap();
    let context = super::super::super::Context {
        hashed: true,
        ..super::super::super::Context::project(dir.path())
    };
    load(&params, &context).unwrap()
}

fn tool_input(step: &Step) -> String {
    match step {
        Step::Uses(step) => {
            assert_eq!(step.uses, crate::actions::INSTALL_ACTION);
            step.with["tool"].as_str().unwrap().to_string()
        }
        other => panic!("expected install-action, got {other:?}"),
    }
}

#[test]
fn each_tool_installs_the_release_the_hash_resolved() {
    let dir = project(&["Cargo.toml", "Cargo.lock"]);
    let module = hashed(
        "tools: [cargo-hack, cargo-deny@0.18, cargo-nextest@0.9.100]",
        &dir,
    );
    let github = module.expand("github").unwrap();
    // The toolchain, the cache, then the tools.
    assert_eq!(github.before.len(), 3);
    let hack = crate::hashing::floating::cargo_tool_output(".", "cargo-hack");
    let deny = crate::hashing::floating::cargo_tool_output(".", "cargo-deny@0.18");
    assert_eq!(
        tool_input(&github.before[2]),
        format!(
            "${{{{ steps.compute_hash.outputs.{hack} && format('cargo-hack@{{0}}', steps.compute_hash.outputs.{hack}) || 'cargo-hack' }}}},\
             ${{{{ steps.compute_hash.outputs.{deny} && format('cargo-deny@{{0}}', steps.compute_hash.outputs.{deny}) || 'cargo-deny@0.18' }}}},\
             cargo-nextest@0.9.100"
        )
    );
    // The output is named by the tool, not its version, so a pin changed without
    // regenerating still reaches the step.
    assert_eq!(
        deny,
        crate::hashing::floating::cargo_tool_output(".", "cargo-deny@0.19")
    );
    assert_ne!(hack, deny);
}

#[test]
fn without_a_hash_step_tools_install_as_written() {
    let dir = project(&["Cargo.toml", "Cargo.lock"]);
    let module = rust("{tools: [cargo-hack, cargo-deny@0.18], cache: false}", &dir).unwrap();
    let github = module.expand("github").unwrap();
    assert_eq!(tool_input(&github.before[1]), "cargo-hack,cargo-deny@0.18");
}

#[test]
fn every_tool_is_a_floating_pin_and_in_the_resolved_parameters() {
    let dir = project(&["Cargo.toml", "Cargo.lock"]);
    let module = rust("tools: [cargo-hack, cargo-deny@0.18.3]", &dir).unwrap();
    let pins = module.floating(dir.path(), &[]).unwrap();
    let tools: Vec<(&str, &str)> = pins
        .iter()
        .filter(|pin| pin.toolchain == crate::hashing::floating::CARGO_TOOL)
        .map(|pin| (pin.channel.as_str(), pin.output.as_deref().unwrap()))
        .collect();
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[0].0, "cargo-hack");
    assert_eq!(tools[1].0, "cargo-deny@0.18.3");
    assert_eq!(
        module.resolved()["tools"],
        serde_json::json!(["cargo-hack", "cargo-deny@0.18.3"])
    );
    // A job without tools has no `tools` key, so its hash is what it was.
    let plain = rust("{}", &dir).unwrap();
    assert!(plain.resolved().get("tools").is_none());
    assert!(
        plain
            .floating(dir.path(), &[])
            .unwrap()
            .iter()
            .all(|pin| pin.toolchain != crate::hashing::floating::CARGO_TOOL)
    );
}

#[test]
fn a_bad_or_repeated_tool_is_refused_when_loading() {
    let dir = project(&["Cargo.toml", "Cargo.lock"]);
    for (params, why) in [
        (
            "tools: [cargo-hack@latest]",
            "a version cigen can't resolve",
        ),
        (
            "tools: [\"cargo-hack,cargo-deny\"]",
            "isn't a tool cigen can install",
        ),
        (
            "tools: [cargo-hack, cargo-hack@0.6]",
            "lists `cargo-hack` twice",
        ),
    ] {
        let error = rust(params, &dir).err().unwrap().to_string();
        assert!(error.contains(why), "{params}: {error}");
    }
}

#[test]
fn tools_are_refused_on_circleci() {
    let dir = project(&["Cargo.toml", "Cargo.lock"]);
    let module = rust("tools: [cargo-hack]", &dir).unwrap();
    let error = module.expand("circleci").err().unwrap().to_string();
    assert!(error.contains("GitHub Actions only"), "{error}");
}
