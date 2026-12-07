//! The published JSON schemas in `schemas/v1/` are generated from the config types. Refresh
//! them with `CIGEN_UPDATE_GOLDEN=1 cargo test --test json_schema`.

use cigen::schema::json;
use std::fs;
use std::path::Path;

#[test]
fn committed_schemas_match_the_config_types() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("schemas/v1");
    let update = std::env::var_os("CIGEN_UPDATE_GOLDEN").is_some();
    let schemas = json::schemas();
    if update {
        fs::create_dir_all(&dir).unwrap();
    }
    for (name, text) in &schemas {
        let path = dir.join(name);
        if update {
            fs::write(&path, text).unwrap();
            continue;
        }
        let committed = fs::read_to_string(&path).unwrap_or_default();
        assert!(
            committed == *text,
            "schemas/v1/{name} is stale. Run `CIGEN_UPDATE_GOLDEN=1 cargo test --test json_schema` \
             and commit the result."
        );
    }
    let mut extra: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| !schemas.contains_key(name.as_str()))
        .collect();
    extra.sort();
    assert!(
        extra.is_empty(),
        "schemas/v1/ holds files that aren't generated: {extra:?}. Delete them."
    );
}

fn validator(name: &str) -> jsonschema::Validator {
    let schema: serde_json::Value =
        serde_json::from_str(&json::schemas()[name]).expect("schema is JSON");
    jsonschema::validator_for(&schema).expect("schema compiles")
}

fn yaml_as_json(path: &Path) -> serde_json::Value {
    let text = fs::read_to_string(path).unwrap();
    let value: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    match value {
        serde_yaml::Value::Null => serde_json::json!({}),
        other => serde_json::to_value(other).unwrap(),
    }
}

fn yaml_files(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut files: Vec<_> = walkdir::WalkDir::new(dir)
        .into_iter()
        .map(|entry| entry.unwrap().into_path())
        .filter(|path| {
            path.is_file()
                && matches!(
                    path.extension().and_then(|ext| ext.to_str()),
                    Some("yml" | "yaml")
                )
        })
        .collect();
    files.sort();
    files
}

/// Which schema a file of a `.cigen/` directory follows, by its path inside it.
fn schema_for(relative: &Path) -> &'static str {
    let parts: Vec<&str> = relative.iter().map(|p| p.to_str().unwrap()).collect();
    match parts.as_slice() {
        ["config.yml"] | ["config", _] => "cigen.schema.json",
        ["commands", _] => "command.schema.json",
        ["templates", _] => "template.schema.json",
        ["workflows", _] | ["workflows", _, "config.yml"] => "workflow.schema.json",
        ["workflows", _, "jobs", ..] => "job.schema.json",
        other => panic!("no schema for {other:?}"),
    }
}

#[test]
fn every_config_in_the_repo_follows_the_schemas() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut dirs = vec![root.join(".cigen")];
    for entry in fs::read_dir(root.join("integration_tests")).unwrap() {
        let dir = entry.unwrap().path().join(".cigen");
        if dir.is_dir() {
            dirs.push(dir);
        }
    }
    dirs.sort();
    let mut checked = 0;
    for dir in dirs {
        cigen::config::load(&dir).expect("the loader accepts it");
        for file in yaml_files(&dir) {
            let relative = file.strip_prefix(&dir).unwrap();
            if relative.starts_with("cache") {
                continue;
            }
            let validator = validator(schema_for(relative));
            let errors: Vec<String> = validator
                .iter_errors(&yaml_as_json(&file))
                .map(|error| format!("{} at {}", error, error.instance_path()))
                .collect();
            assert!(errors.is_empty(), "{}: {errors:#?}", file.display());
            checked += 1;
        }
    }
    assert!(checked > 10, "only {checked} files checked");
}

#[test]
fn the_schemas_reject_what_the_loader_rejects() {
    let cases = [
        ("cigen.schema.json", "provider: github\nprojects: {}\n"),
        ("cigen.schema.json", "provider: gitlab\n"),
        ("workflow.schema.json", "on: { push: {} }\n"),
        ("job.schema.json", "requires: [build]\n"),
        ("job.schema.json", "runs-on: ubuntu-latest\n"),
        ("job.schema.json", "steps: []\n$schema: x\n"),
    ];
    for (schema, yaml) in cases {
        let value: serde_yaml::Value = serde_yaml::from_str(yaml).unwrap();
        let instance = serde_json::to_value(value).unwrap();
        assert!(
            !validator(schema).is_valid(&instance),
            "{schema} accepts {yaml}"
        );
    }
    let open_blocks = "provider: github\ngithub: { anything: [1] }\nworkflows:\n  ci:\n    github: { on: { push: {} } }\n    jobs:\n      test:\n        github: { timeout-minutes: 5 }\n        steps:\n          - run: true\n";
    let value: serde_yaml::Value = serde_yaml::from_str(open_blocks).unwrap();
    let instance = serde_json::to_value(value).unwrap();
    assert!(validator("cigen.schema.json").is_valid(&instance));
    cigen::config::from_str(open_blocks).expect("the loader accepts it too");
}
