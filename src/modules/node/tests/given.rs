//! `version:` beside Node's version files (`.nvmrc`, `.node-version`, a `nodejs` line in
//! `.tool-versions`): accepted when they all name the same version, a leading `v` aside, and
//! every file is hashed; a mismatch names each file and `version:`.
use super::*;

fn npm(files: &[(&'static str, &'static str)]) -> TempDir {
    let npm: &[(&str, &str)] = &[
        ("package.json", r#"{"packageManager": "npm@10.9.0"}"#),
        ("package-lock.json", "{}"),
    ];
    project(&[npm, files].concat())
}

const FILES: &[(&str, &str)] = &[
    (".nvmrc", "v22.11.0\n"),
    (".node-version", "22.11.0\n"),
    (".tool-versions", "ruby 3.4.1\nnodejs 22.11.0\n"),
];

#[test]
fn a_matching_version_is_accepted_and_every_file_is_hashed() {
    let dir = npm(FILES);
    for given in ["22.11.0", "v22.11.0"] {
        let module = node(&format!("{{ version: '{given}' }}"), &dir).unwrap();
        assert_eq!(
            module.resolved()["version"],
            serde_json::json!({
                "given": given,
                "files": [".nvmrc", ".node-version", ".tool-versions"],
            })
        );
        let inputs = module.inputs();
        for file in [".nvmrc", ".node-version", ".tool-versions"] {
            assert!(inputs.contains(&file.to_string()), "{file}: {inputs:?}");
        }
        let steps = summary(&module.expand("github").unwrap().before);
        let setup = steps
            .iter()
            .find(|step| step.starts_with("Set up Node"))
            .unwrap();
        assert!(
            setup.contains(&format!(r#""node-version":"{given}""#)),
            "{setup}"
        );
        assert!(!setup.contains("node-version-file"), "{setup}");
    }
}

#[test]
fn a_mismatch_names_each_file_and_version() {
    // A partial version follows new releases, so it doesn't match an exact one.
    for given in ["22", "22.12.0"] {
        let error = error(node(&format!("{{ version: '{given}' }}"), &npm(FILES)));
        assert!(
            error.contains(&format!(
                "`version: {given}` doesn't match Node's version files: `.nvmrc` pins `v22.11.0`, \
                 `.node-version` pins `22.11.0`, `.tool-versions` pins `22.11.0`; make them name the \
                 same version (a leading `v` aside), or remove `version:`"
            )),
            "{error}"
        );
    }
    // One file out of line is a mismatch too, and only that file is named.
    let dir = npm(&[(".nvmrc", "22.11.0\n"), (".node-version", "22.12.0\n")]);
    let error = error(node("{ version: '22.11.0' }", &dir));
    assert!(
        error.contains("Node's version files: `.node-version` pins `22.12.0`; make them"),
        "{error}"
    );
}

#[test]
fn preinstalled_ignores_version_files() {
    let dir = npm(&[(".nvmrc", "20\n"), (".tool-versions", "nodejs 22.11.0\n")]);
    let module = node("{ version: preinstalled }", &dir).unwrap();
    assert_eq!(module.resolved()["version"], "preinstalled");
    assert!(!module.inputs().contains(&".tool-versions".to_string()));
}
