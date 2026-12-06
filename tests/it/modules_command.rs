//! `cigen modules list` and `cigen modules show`: every registered module, as the generated
//! index `src/modules/README.md` lists it, and each one's parameters and README.

use crate::support;

use serde_json::Value;

fn cigen_json(args: &[&str]) -> Value {
    let output = support::cigen().args(args).output().unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

/// The index's rows, as cells: name, summary, family, providers, parameters.
fn index_rows() -> Vec<Vec<String>> {
    let index =
        std::fs::read_to_string(support::repo_root().join("src/modules/README.md")).unwrap();
    index
        .lines()
        .filter(|line| line.starts_with("| [`"))
        .map(|line| {
            line.trim_matches('|')
                .split(" | ")
                .map(|cell| cell.trim().to_string())
                .collect()
        })
        .collect()
}

#[test]
fn the_list_matches_the_generated_index() {
    let listed = cigen_json(&["modules", "list", "--format", "json"]);
    let modules = listed["modules"].as_array().unwrap();
    let rows = index_rows();
    assert!(!rows.is_empty());
    assert_eq!(modules.len(), rows.len(), "{listed}");
    for (module, row) in modules.iter().zip(&rows) {
        let name = text(&module["name"]);
        assert_eq!(row[0], format!("[`{name}`]({name}/README.md)"));
        assert_eq!(row[1], text(&module["summary"]), "{name}");
        assert_eq!(
            row[2],
            module["family"].as_str().unwrap_or("none"),
            "{name}"
        );
        let providers: Vec<&str> = module["providers"]
            .as_array()
            .unwrap()
            .iter()
            .map(text)
            .collect();
        assert_eq!(row[3], providers.join(", "), "{name}");
        let parameters: Vec<String> = module["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .map(|parameter| format!("`{}`", text(&parameter["name"])))
            .collect();
        assert_eq!(row[4], parameters.join(", "), "{name}");
        assert!(
            module.get("readme").is_none(),
            "{name}: the list leaves READMEs out"
        );
    }
}

#[test]
fn show_gives_a_modules_parameters_and_readme() {
    for row in index_rows() {
        let name = row[0]
            .trim_start_matches("[`")
            .split('`')
            .next()
            .unwrap()
            .to_string();
        let module = cigen_json(&["modules", "show", &name, "--format", "json"]);
        let readme = std::fs::read_to_string(
            support::repo_root().join(format!("src/modules/{name}/README.md")),
        )
        .unwrap();
        assert_eq!(text(&module["readme"]), readme, "{name}");
        for parameter in module["parameters"].as_array().unwrap() {
            let parameter_name = text(&parameter["name"]);
            assert!(
                !text(&parameter["default"]).is_empty(),
                "{name}.{parameter_name}"
            );
            assert!(
                !text(&parameter["meaning"]).is_empty(),
                "{name}.{parameter_name}"
            );
            // The README's parameter table documents each one.
            assert!(
                readme.contains(&format!("`{parameter_name}`")),
                "{name}: `{parameter_name}`"
            );
        }
    }
}

#[test]
fn the_text_forms_name_each_module_and_its_parameters() {
    let output = support::cigen().args(["modules", "list"]).output().unwrap();
    let listed = String::from_utf8(output.stdout).unwrap();
    assert!(
        listed.contains("rust: Installs the Rust toolchain"),
        "{listed}"
    );
    assert!(
        listed.contains("  family: none; providers: circleci, github; needs first: rust"),
        "{listed}"
    );
    assert!(
        listed.ends_with("`cigen modules show <name>` shows a module's parameters and docs.\n")
    );

    let output = support::cigen()
        .args(["modules", "show", "rust"])
        .output()
        .unwrap();
    let shown = String::from_utf8(output.stdout).unwrap();
    assert!(shown.starts_with("Module `rust`: "), "{shown}");
    assert!(
        shown.contains("\nParameters:\n  toolchain (default: "),
        "{shown}"
    );
    assert!(shown.contains("# `rust` module"), "{shown}");
}

#[test]
fn an_unknown_module_suggests_the_closest() {
    let output = support::cigen()
        .args(["modules", "show", "rus"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("there's no module named `rus`; did you mean `rust`?"),
        "{stderr}"
    );
}
