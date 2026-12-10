use super::*;

#[test]
fn nightly_builds_are_refused_wherever_they_are_pinned() {
    for version in [
        "head",
        "ruby-head",
        "jruby-head",
        "truffleruby+graalvm-head",
        "debug",
        "ruby-asan",
    ] {
        let dir = project(&[APP[0], APP[1], (".ruby-version", version)]);
        let message = error(ruby("{}", &dir));
        assert!(message.contains("nightly build"), "{version}: {message}");
        let dir = project(&[APP[0], APP[1]]);
        let message = error(ruby(&format!("{{ version: {version} }}"), &dir));
        assert!(message.contains("nightly build"), "{version}: {message}");
    }
    let dir = project(&[APP[0], APP[1], (".tool-versions", "ruby head\n")]);
    assert!(error(ruby("{}", &dir)).contains("nightly build"));
}

#[test]
fn version_pins_are_checked() {
    let dir = project(APP);
    let message = error(ruby("{ version: 3.4.1 }", &dir));
    assert!(message.contains("both pin Ruby"), "{message}");

    let dir = project(&[APP[0], APP[1]]);
    let message = error(ruby("{}", &dir));
    assert!(message.contains("nothing pins Ruby"), "{message}");

    // A `.tool-versions` with no Ruby doesn't pin it.
    let dir = project(&[
        APP[0],
        APP[1],
        (".ruby-version", "3.4.1"),
        (".tool-versions", "nodejs 22\n"),
    ]);
    assert!(ruby("{}", &dir).is_ok());
    let dir = project(&[APP[0], APP[1], (".tool-versions", "ruby 3.4.1 system\n")]);
    assert!(error(ruby("{}", &dir)).contains("more than one Ruby"));
    let dir = project(&[APP[0], APP[1], (".ruby-version", "\n")]);
    assert!(error(ruby("{}", &dir)).contains("is empty"));
    let dir = project(&[APP[0], APP[1]]);
    assert!(error(ruby("{ version: '3.4; rm -rf /' }", &dir)).contains("shell command"));
    let dir = project(&[APP[0], APP[1], (".ruby-version", "3.4 # comment\n")]);
    let message = error(ruby("{}", &dir));
    assert!(
        message.starts_with("`.ruby-version` names `3.4 # comment`"),
        "{message}"
    );
    let dir = project(&[APP[0], APP[1], (".ruby-version", "preinstalled\n")]);
    let message = error(ruby("{}", &dir));
    assert!(
        message.contains("only the module's `version:` parameter takes"),
        "{message}"
    );
    for (file, contents) in [
        (".ruby-version", "system\n"),
        (".tool-versions", "ruby system\n"),
    ] {
        let dir = project(&[APP[0], APP[1], (file, contents)]);
        let message = error(ruby("{}", &dir));
        assert!(message.contains("names `system`"), "{file}: {message}");
        assert!(
            message.contains("version: preinstalled"),
            "{file}: {message}"
        );
    }
    // A version file beside the Gemfile wins over the root's.
    let dir = project(&[
        ("api/Gemfile", ""),
        ("api/Gemfile.lock", ""),
        ("api/.ruby-version", "3.3.6\n"),
        (".ruby-version", "3.4.1\n"),
    ]);
    let module = ruby("{ path: api }", &dir).unwrap();
    assert_eq!(
        module.resolved()["version"],
        serde_json::json!({ "file": "api/.ruby-version", "version": "3.3.6" })
    );
    // Every folder whose version file is an input is read, nearest first.
    let dir = project(&[
        ("apps/api/Gemfile", ""),
        ("apps/api/Gemfile.lock", ""),
        ("apps/.ruby-version", "3.3.6\n"),
        (".ruby-version", "3.4.1\n"),
    ]);
    let module = ruby("{ path: apps/api }", &dir).unwrap();
    assert_eq!(
        module.resolved()["version"],
        serde_json::json!({ "file": "apps/.ruby-version", "version": "3.3.6" })
    );
}

#[test]
fn the_gemfile_and_lockfile_are_checked() {
    let dir = project(&[(".ruby-version", "3.4.1\n")]);
    assert!(error(ruby("{}", &dir)).contains("there's no `Gemfile`"));
    let dir = project(&[APP[0], APP[2]]);
    let message = error(ruby("{}", &dir));
    assert!(message.contains("there's no `Gemfile.lock`"), "{message}");
    assert!(ruby("{ install: false, cache: false }", &dir).is_ok());
    let dir = project(&[APP[0], APP[1], APP[2], ("gems.rb", "")]);
    assert!(error(ruby("{}", &dir)).contains("Bundler refuses that"));
    let dir = project(APP);
    assert!(error(ruby("{ install: false }", &dir)).contains("set `install: true`"));
    assert!(error(ruby("{ without: ['a b'] }", &dir)).contains("shell command"));
}

#[test]
fn inputs_cover_bundler_files_in_path_and_above_but_never_the_installed_gems() {
    let dir = project(&[
        ("apps/api/Gemfile", ""),
        ("apps/api/Gemfile.lock", ""),
        (".ruby-version", "3.4.1\n"),
    ]);
    let inputs = ruby("{ path: apps/api }", &dir).unwrap().inputs();
    for expected in [
        "apps/api/Gemfile",
        "apps/api/Gemfile.lock",
        "apps/api/*.gemspec",
        "apps/api/.bundle/config",
        "apps/api/.ruby-version",
        "apps/Gemfile",
        "/Gemfile",
        "/.ruby-version",
        "/.tool-versions",
        "/gems.locked",
    ] {
        assert!(
            inputs.contains(&expected.to_string()),
            "{expected}: {inputs:?}"
        );
    }
    assert!(
        !inputs.iter().any(|input| input.contains("vendor")),
        "{inputs:?}"
    );
}

#[test]
fn path_gems_add_their_gemspecs_as_inputs() {
    let dir = project(&[
        APP[0],
        APP[2],
        (
            "Gemfile.lock",
            "PATH\n  remote: engines/billing\n  specs:\n    billing (0.1.0)\n\nGEM\n  remote: https://rubygems.org/\n  specs:\n    rake (13.2.1)\n",
        ),
    ]);
    let inputs = ruby("{}", &dir).unwrap().inputs();
    assert!(
        inputs.contains(&"engines/billing/*.gemspec".to_string()),
        "{inputs:?}"
    );
    let dir = project(&[
        APP[0],
        APP[2],
        (
            "Gemfile.lock",
            "PATH\n  remote: ../elsewhere\n  specs:\n    x (1.0)\n",
        ),
    ]);
    assert!(error(ruby("{}", &dir)).contains("outside the repository"));
}

/// #593: `.ruby-version` (rbenv, chruby) and `.tool-versions` (asdf, mise) that name the same Ruby
/// are both accepted, the `ruby-` prefix aside, and both are inputs. setup-ruby reads
/// `.ruby-version`.
#[test]
fn version_files_that_agree_are_both_hashed() {
    for (ruby_version, tool_versions) in [
        ("4.0.10\n", "ruby 4.0.10\n"),
        ("ruby-4.0.10\n", "nodejs 22.11.0\nruby 4.0.10 # for asdf\n"),
        (" 4.0.10 \n", "  ruby   ruby-4.0.10\nyarn 1.22.22\n"),
    ] {
        let dir = project(&[
            APP[0],
            APP[1],
            (".ruby-version", ruby_version),
            (".tool-versions", tool_versions),
        ]);
        let module = ruby("{}", &dir).unwrap();
        let resolved = module.resolved();
        assert_eq!(resolved["version"]["file"], ".ruby-version", "{resolved}");
        assert_eq!(
            resolved["version"]["also"],
            serde_json::json!([".tool-versions"]),
            "{resolved}"
        );
        let inputs = module.inputs();
        for file in ["/.ruby-version", "/.tool-versions"] {
            assert!(inputs.contains(&file.to_string()), "{file}: {inputs:?}");
        }
    }
    // A pair in `path` wins over the root's, which needn't agree with it.
    let dir = project(&[
        ("api/Gemfile", ""),
        ("api/Gemfile.lock", ""),
        ("api/.ruby-version", "3.3.6\n"),
        ("api/.tool-versions", "ruby 3.3.6\n"),
        (".ruby-version", "4.0.10\n"),
    ]);
    let resolved = ruby("{ path: api }", &dir).unwrap().resolved();
    assert_eq!(
        resolved["version"],
        serde_json::json!({
            "file": "api/.ruby-version",
            "version": "3.3.6",
            "also": ["api/.tool-versions"],
        })
    );
}

#[test]
fn version_files_that_disagree_fail_naming_both() {
    let dir = project(&[
        APP[0],
        APP[1],
        (".ruby-version", "4.0.10\n"),
        (".tool-versions", "ruby 3.4.1\n"),
    ]);
    assert_eq!(
        error(ruby("{}", &dir)),
        "`.ruby-version` pins Ruby `4.0.10` but `.tool-versions` pins `3.4.1`; setup-ruby reads \
         `.ruby-version`, so change the `ruby` line in `.tool-versions` to `ruby 4.0.10` (or delete that line)"
    );
}

/// As in the node module, `version:` and a version file both pin Ruby, so the two together are
/// an error, whether one file or two that agree.
#[test]
fn version_with_version_files_fails_naming_them() {
    let dir = project(&[
        APP[0],
        APP[1],
        (".ruby-version", "4.0.10\n"),
        (".tool-versions", "ruby 4.0.10\n"),
    ]);
    assert_eq!(
        error(ruby("{ version: 4.0.10 }", &dir)),
        "`version: 4.0.10`, `.ruby-version` and `.tool-versions` all pin Ruby; remove `version:`, or both \
         files' pins"
    );
    let module = ruby("{ version: preinstalled }", &dir).unwrap();
    assert_eq!(module.resolved()["version"], "preinstalled");
}
