//! A job with a hash step on GitHub: setup-node installs the release the hash step resolved.
use super::*;
use crate::hashing::floating::node_release_output;

fn hashed_node(params: &str, dir: &TempDir) -> Box<dyn Module> {
    let params: Mapping = serde_yaml::from_str(params).unwrap();
    load(
        &params,
        &Context {
            root: dir.path(),
            image: "",
            job: "test",
            hashed: true,
            env: Vec::new(),
            default_branch: "main",
        },
    )
    .unwrap()
}

fn setup_node(module: &dyn Module) -> serde_json::Value {
    let expansion = module.expand("github").unwrap();
    let step = expansion
        .before
        .iter()
        .find_map(|step| match step {
            Step::Uses(uses) if uses.uses == SETUP_NODE => Some(uses),
            _ => None,
        })
        .expect("a setup-node step");
    serde_json::to_value(&step.with).unwrap()
}

#[test]
fn a_loose_version_installs_the_release_the_hash_step_wrote() {
    let dir = project(&[
        ("package.json", r#"{"packageManager": "pnpm@9.15.0"}"#),
        ("pnpm-lock.yaml", ""),
    ]);
    let output = node_release_output(".");
    let with = setup_node(hashed_node("{ version: '22' }", &dir).as_ref());
    assert_eq!(
        with["node-version"],
        format!("${{{{ steps.compute_hash.outputs.{output} || '22' }}}}")
    );
    assert_eq!(with["check-latest"], true);
    // A quote in a range is doubled inside the expression's string.
    let with = setup_node(hashed_node("{ version: \">=20 <23 || 'x'\" }", &dir).as_ref());
    assert!(
        with["node-version"]
            .as_str()
            .unwrap()
            .ends_with("|| '>=20 <23 || ''x''' }}"),
        "{with}"
    );
}

#[test]
fn a_version_file_is_setup_nodes_fallback() {
    let dir = project(PNPM);
    let output = node_release_output(".");
    let with = setup_node(hashed_node("{}", &dir).as_ref());
    assert_eq!(
        with["node-version"],
        format!("${{{{ steps.compute_hash.outputs.{output} }}}}")
    );
    // Only when the output is empty: setup-node warns when it gets both.
    assert_eq!(
        with["node-version-file"],
        format!("${{{{ steps.compute_hash.outputs.{output} == '' && '.nvmrc' || '' }}}}")
    );
}

#[test]
fn an_exact_version_reads_the_output_too_and_no_hash_step_gives_it_as_written() {
    let dir = project(&[
        ("package.json", r#"{"packageManager": "pnpm@9.15.0"}"#),
        ("pnpm-lock.yaml", ""),
    ]);
    let output = node_release_output(".");
    let with = setup_node(hashed_node("{ version: '22.11.0' }", &dir).as_ref());
    assert_eq!(
        with["node-version"],
        format!("${{{{ steps.compute_hash.outputs.{output} || '22.11.0' }}}}")
    );
    assert!(with.get("check-latest").is_none());
    let unhashed = node("{ version: '22' }", &dir).unwrap();
    assert_eq!(setup_node(unhashed.as_ref())["node-version"], "22");
}

#[test]
fn each_module_path_has_its_own_output() {
    assert_ne!(node_release_output("."), node_release_output("web"));
    assert_eq!(node_release_output("web"), node_release_output("web"));
    assert!(
        node_release_output("apps/web site")
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    );
}
