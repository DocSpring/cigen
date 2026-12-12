use super::*;

fn module(yaml: &str) -> ModuleUse {
    serde_yaml::from_str(yaml).unwrap()
}

#[test]
fn an_unknown_module_names_the_closest() {
    let error = spec("rsut").err().unwrap().to_string();
    assert!(error.contains("did you mean `rust`?"), "{error}");
    let error = spec("elixir").err().unwrap().to_string();
    assert!(
        error.contains(
            "the modules are `go`, `java`, `kache`, `node`, `playwright`, `python`, `ruby`, `rust`, `services`"
        ),
        "{error}"
    );
}

#[test]
fn an_unknown_parameter_names_the_closest() {
    let dir = tempfile::tempdir().unwrap();
    let error = load(
        &module("rust: { component: [clippy] }"),
        &Context::project(dir.path()),
    )
    .err()
    .unwrap()
    .to_string();
    assert!(error.contains("did you mean `components`?"), "{error}");
}

#[test]
fn paths_stay_inside_the_project() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("docs")).unwrap();
    assert_eq!(module_path(".", dir.path()).unwrap(), ".");
    assert_eq!(module_path("./docs/", dir.path()).unwrap(), "docs");
    assert!(module_path("../x", dir.path()).is_err());
    assert!(module_path("missing", dir.path()).is_err());
    assert!(module_path("docs;rm", dir.path()).is_err());
}
