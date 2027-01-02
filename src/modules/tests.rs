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
            "the modules are `apt`, `deno`, `go`, `java`, `kache`, `node`, `playwright`, `python`, `ruby`, `rust`, `services`"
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

/// A module whose code reads `context.hashed` says so (`reads_hashed`): a job is asked whether
/// it has a hash step only for such a module (#950), so one that reads it without saying would
/// be told `false` on every job.
#[test]
fn every_module_that_reads_hashed_says_so() {
    fn reads(dir: &std::path::Path) -> bool {
        std::fs::read_dir(dir).unwrap().any(|entry| {
            let path = entry.unwrap().path();
            match path.is_dir() {
                true => reads(&path),
                false => {
                    path.extension().is_some_and(|ext| ext == "rs")
                        && std::fs::read_to_string(&path)
                            .unwrap()
                            .contains("context.hashed")
                }
            }
        })
    }
    let modules = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/modules");
    for spec in super::REGISTRY {
        assert_eq!(
            reads(&modules.join(spec.name)),
            spec.reads_hashed,
            "module `{}`: `reads_hashed` must say whether its code reads `context.hashed`",
            spec.name
        );
    }
}
