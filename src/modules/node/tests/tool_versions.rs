//! #594: a `nodejs` line in `.tool-versions` pins Node like `.nvmrc` and `.node-version`, under
//! the same agree-or-error rule (#368).
use super::*;

const NPM: &[(&str, &str)] = &[
    ("package.json", r#"{"packageManager": "npm@10.9.0"}"#),
    ("package-lock.json", "{}"),
];

fn with(files: &[(&'static str, &'static str)]) -> TempDir {
    project(&[NPM, files].concat())
}

fn setup_node_with(module: &dyn Module) -> String {
    summary(&module.expand("github").unwrap().before)
        .into_iter()
        .find(|step| step.starts_with("Set up Node"))
        .expect("a setup-node step")
}

#[test]
fn a_nodejs_line_pins_node_and_is_an_input() {
    let dir = with(&[(".tool-versions", "ruby 3.4.1\nnodejs 22.11.0\n")]);
    let module = node("{}", &dir).unwrap();
    assert_eq!(
        module.resolved()["version"],
        serde_json::json!({ "file": ".tool-versions", "version": "22.11.0" })
    );
    assert!(module.inputs().contains(&".tool-versions".to_string()));
    // setup-node reads a plain line itself.
    assert!(
        setup_node_with(module.as_ref()).contains(r#""node-version-file":".tool-versions""#),
        "{}",
        setup_node_with(module.as_ref())
    );
    // In `path`, before the root's.
    let dir = with(&[
        ("web/package.json", r#"{"packageManager": "npm@10.9.0"}"#),
        ("web/package-lock.json", "{}"),
        ("web/.tool-versions", "node 24.1.0\n"),
        (".tool-versions", "nodejs 22.11.0\n"),
    ]);
    let module = node("{ path: web }", &dir).unwrap();
    assert_eq!(module.resolved()["version"]["file"], "web/.tool-versions");
    assert!(module.inputs().contains(&"web/.tool-versions".to_string()));
}

#[test]
fn a_line_setup_node_cant_read_gives_it_the_first_version() {
    let dir = with(&[(".tool-versions", "nodejs 22.11.0 20.18.0 # LTS\n")]);
    let module = node("{}", &dir).unwrap();
    assert_eq!(module.resolved()["version"]["version"], "22.11.0");
    let step = setup_node_with(module.as_ref());
    assert!(step.contains(r#""node-version":"22.11.0""#), "{step}");
    assert!(!step.contains("node-version-file"), "{step}");
    assert!(module.inputs().contains(&".tool-versions".to_string()));
}

#[test]
fn a_file_without_a_nodejs_line_changes_nothing() {
    let dir = with(&[(".nvmrc", "22\n"), (".tool-versions", "ruby 3.4.1\n")]);
    let module = node("{}", &dir).unwrap();
    assert_eq!(
        module.resolved()["version"],
        serde_json::json!({ "file": ".nvmrc", "version": "22" })
    );
    assert!(!module.inputs().contains(&".tool-versions".to_string()));
    // Nor does `version:` meet a pin in it.
    let dir = with(&[(".tool-versions", "ruby 3.4.1\n")]);
    let module = node("{ version: '22.11.0' }", &dir).unwrap();
    assert_eq!(
        module.resolved()["version"],
        serde_json::json!({ "given": "22.11.0" })
    );
    assert!(!module.inputs().contains(&".tool-versions".to_string()));
}

#[test]
fn files_that_agree_are_all_hashed_and_a_disagreement_names_both() {
    let dir = with(&[
        (".nvmrc", "v22.11.0\n"),
        (".tool-versions", "nodejs 22.11.0\nyarn 1.22.22\n"),
    ]);
    let module = node("{}", &dir).unwrap();
    let resolved = module.resolved();
    assert_eq!(resolved["version"]["file"], ".nvmrc", "{resolved}");
    assert_eq!(
        resolved["version"]["also"][0], ".tool-versions",
        "{resolved}"
    );
    let inputs = module.inputs();
    for input in [".nvmrc", ".tool-versions"] {
        assert!(inputs.contains(&input.to_string()), "{input}: {inputs:?}");
    }
    let dir = with(&[
        (".node-version", "22.11.0\n"),
        (".tool-versions", "nodejs 20.18.0\n"),
    ]);
    assert!(error(node("{}", &dir)).contains(
        "`.node-version` pins Node `22.11.0` but `.tool-versions` pins `20.18.0`; setup-node reads \
         `.node-version`, so change the `nodejs` line in `.tool-versions` to `22.11.0`"
    ));
}
