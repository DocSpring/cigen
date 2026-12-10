//! `version:` beside Ruby's version files (`.ruby-version`, a `ruby` line in `.tool-versions`):
//! accepted when they all name the same version, trimmed and a `ruby-` prefix aside, and every
//! file is hashed; a mismatch names each file and `version:`.
use super::*;
use crate::modules::ruby::expand::SETUP_RUBY;

const FILES: &[(&str, &str)] = &[
    APP[0],
    APP[1],
    (".ruby-version", "ruby-4.0.10\n"),
    (".tool-versions", "nodejs 22.11.0\nruby 4.0.10 # for asdf\n"),
];

#[test]
fn a_matching_version_is_accepted_and_every_file_is_hashed() {
    let dir = project(FILES);
    for given in ["4.0.10", "ruby-4.0.10"] {
        let module = ruby(&format!("{{ version: '{given}' }}"), &dir).unwrap();
        assert_eq!(
            module.resolved()["version"],
            serde_json::json!({ "given": given, "files": [".ruby-version", ".tool-versions"] })
        );
        let inputs = module.inputs();
        for file in ["/.ruby-version", "/.tool-versions"] {
            assert!(inputs.contains(&file.to_string()), "{file}: {inputs:?}");
        }
        // setup-ruby gets `version:`, as when it's given without files.
        let steps = summary(&module.expand("github").unwrap().before);
        assert_eq!(
            steps[0],
            format!("Set up Ruby: {SETUP_RUBY} {{\"ruby-version\":\"{given}\"}}")
        );
    }
    // One file alone matches too.
    let dir = project(&[APP[0], APP[1], (".tool-versions", "ruby 4.0.10\n")]);
    let module = ruby("{ version: 4.0.10 }", &dir).unwrap();
    assert_eq!(
        module.resolved()["version"]["files"],
        serde_json::json!([".tool-versions"])
    );
}

#[test]
fn a_mismatch_names_each_file_and_version() {
    // A partial version follows new releases, so it doesn't match an exact one.
    for given in ["4.0", "4.0.11", "3.4"] {
        let message = error(ruby(&format!("{{ version: '{given}' }}"), &project(FILES)));
        assert_eq!(
            message,
            format!(
                "`version: {given}` doesn't match Ruby's version files: `.ruby-version` pins \
                 `ruby-4.0.10`, `.tool-versions` pins `4.0.10`; make them name the same version (a \
                 `ruby-` prefix aside), or remove `version:`"
            )
        );
    }
    // One file out of line is a mismatch too.
    let dir = project(&[
        APP[0],
        APP[1],
        (".ruby-version", "4.0.10\n"),
        (".tool-versions", "ruby 3.4.1\n"),
    ]);
    let message = error(ruby("{ version: 4.0.10 }", &dir));
    assert!(
        message.contains("`.tool-versions` pins `3.4.1`"),
        "{message}"
    );
}

#[test]
fn preinstalled_ignores_version_files() {
    let dir = project(&[APP[0], APP[1], (".ruby-version", "3.3.6\n")]);
    let module = ruby("{ version: preinstalled }", &dir).unwrap();
    assert_eq!(module.resolved()["version"], "preinstalled");
}
