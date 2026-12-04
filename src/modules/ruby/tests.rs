use super::expand::SETUP_RUBY;
use super::*;
use crate::modules::Context;
use crate::schema::Step;
use std::fs;
use tempfile::TempDir;

fn project(files: &[(&str, &str)]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, contents) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    dir
}

const APP: &[(&str, &str)] = &[
    ("Gemfile", "source 'https://rubygems.org'\n"),
    ("Gemfile.lock", "GEM\n"),
    (".ruby-version", "3.4.1\n"),
];

fn ruby(params: &str, dir: &TempDir) -> Result<Box<dyn Module>> {
    ruby_on(params, dir, "")
}

fn ruby_on(params: &str, dir: &TempDir, image: &str) -> Result<Box<dyn Module>> {
    let params: Mapping = serde_yaml::from_str(params).unwrap();
    load(
        &params,
        &Context {
            root: dir.path(),
            image,
            job: "test",
        },
    )
}

fn error(result: Result<Box<dyn Module>>) -> String {
    format!("{:#}", result.err().expect("an error"))
}

/// Each step as `name: what it runs or uses`.
fn summary(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .map(|step| match step {
            Step::Run(run) => format!(
                "{}: {}",
                run.name.as_deref().unwrap(),
                run.run.command().trim()
            ),
            Step::Uses(uses) => {
                let with = serde_json::to_string(&uses.with).unwrap();
                format!("{}: {} {with}", uses.name.as_deref().unwrap(), uses.uses)
            }
            Step::RestoreCache { restore_cache } => {
                format!("restore: {}", restore_cache.keys.join(" | "))
            }
            Step::SaveCache { save_cache } => format!(
                "save: {} {}",
                save_cache.key.as_deref().unwrap(),
                save_cache.paths.join(",")
            ),
            Step::Custom(_) => "custom".to_string(),
        })
        .collect()
}

#[test]
fn github_uses_setup_ruby_with_its_bundler_cache() {
    let dir = project(APP);
    let expansion = ruby("{}", &dir).unwrap().expand("github").unwrap();
    assert_eq!(
        summary(&expansion.before),
        [format!(
            "Set up Ruby: {SETUP_RUBY} {{\"bundler-cache\":true,\"ruby-version\":\"3.4.1\"}}"
        )]
    );
    assert!(expansion.after.is_empty());
}

#[test]
fn github_without_the_cache_runs_a_frozen_install_in_path() {
    let dir = project(&[
        ("api/Gemfile", "source 'https://rubygems.org'\n"),
        ("api/Gemfile.lock", "GEM\n"),
        (".tool-versions", "nodejs 22.11.0\nruby 3.3.6 # pinned\n"),
    ]);
    let expansion = ruby(
        "{ path: api, cache: false, without: [development, test] }",
        &dir,
    )
    .unwrap()
    .expand("github")
    .unwrap();
    assert_eq!(
        summary(&expansion.before),
        [
            "Leave out Bundler groups: echo \"BUNDLE_WITHOUT=development:test\" >> \"$GITHUB_ENV\""
                .to_string(),
            format!(
                "Set up Ruby: {SETUP_RUBY} {{\"ruby-version\":\"3.3.6\",\"working-directory\":\"api\"}}"
            ),
            "Install gems: cd api && BUNDLE_FROZEN=true bundle install".to_string(),
        ]
    );
}

#[test]
fn circleci_keys_the_gem_cache_by_the_ruby_it_runs() {
    let dir = project(APP);
    let expansion = ruby_on("{}", &dir, "cimg/ruby:3.4.1")
        .unwrap()
        .expand("circleci")
        .unwrap();
    let before = summary(&expansion.before);
    assert_eq!(before.len(), 3, "{before:#?}");
    assert!(
        before[0]
            .contains("echo \"export BUNDLE_PATH=\\\"$PWD/vendor/bundle\\\"\" >> \"$BASH_ENV\""),
        "{}",
        before[0]
    );
    assert!(
        before[0].contains("export BUNDLE_FROZEN=true"),
        "{}",
        before[0]
    );
    assert!(
        before[0].contains(
            "RUBY_ENGINE_VERSION, \" \", RUBY_PLATFORM' > \"${TMPDIR:-/tmp}/cigen/ruby-version\""
        ),
        "{}",
        before[0]
    );
    let prefix = "ruby-v1-{{ arch }}-{{ checksum \"/tmp/cigen/ruby-version\" }}-";
    assert_eq!(
        before[1],
        format!("restore: {prefix}{{{{ checksum \"Gemfile.lock\" }}}} | {prefix}")
    );
    assert_eq!(before[2], "Install gems: bundle install");
    assert_eq!(
        summary(&expansion.after),
        [format!(
            "save: {prefix}{{{{ checksum \"Gemfile.lock\" }}}} vendor/bundle"
        )]
    );
}

#[test]
fn circleci_in_a_subdirectory_installs_and_caches_there() {
    let dir = project(&[
        ("api/gems.rb", "source 'https://rubygems.org'\n"),
        ("api/gems.locked", "GEM\n"),
        ("api/.ruby-version", "ruby-3.4.1\n"),
    ]);
    let expansion = ruby_on(
        "{ path: api, without: [development] }",
        &dir,
        "ruby:3.4.1-slim",
    )
    .unwrap()
    .expand("circleci")
    .unwrap();
    let before = summary(&expansion.before);
    assert!(
        before[0].contains("$PWD/api/vendor/bundle"),
        "{}",
        before[0]
    );
    assert!(
        before[0].contains("echo 'export BUNDLE_WITHOUT=development' >> \"$BASH_ENV\""),
        "{}",
        before[0]
    );
    assert!(
        before[1].contains("checksum \"api/gems.locked\""),
        "{}",
        before[1]
    );
    assert_eq!(before[2], "Install gems: cd api && bundle install");
    assert!(summary(&expansion.after)[0].ends_with(" api/vendor/bundle"));
}

#[test]
fn circleci_without_install_adds_nothing() {
    let dir = project(APP);
    let expansion = ruby_on("{ install: false, cache: false }", &dir, "cimg/ruby:3.4.1")
        .unwrap()
        .expand("circleci")
        .unwrap();
    assert!(expansion.before.is_empty() && expansion.after.is_empty());
}

#[test]
fn circleci_checks_the_image_against_the_pin() {
    let dir = project(APP);
    for image in [
        "cimg/ruby:3.4.1",
        "cimg/ruby:3.4.1-browsers",
        "ruby:3.4.1-slim",
        "docker.io/library/ruby:3.4.1",
    ] {
        assert!(
            ruby_on("{}", &dir, image)
                .unwrap()
                .expand("circleci")
                .is_ok(),
            "{image}"
        );
    }
    let error = ruby_on("{}", &dir, "cimg/ruby:3.3.6")
        .unwrap()
        .expand("circleci")
        .unwrap_err()
        .to_string();
    assert!(error.contains("doesn't have Ruby `3.4.1`"), "{error}");
    let error = ruby_on("{}", &dir, "cimg/base:current")
        .unwrap()
        .expand("circleci")
        .unwrap_err()
        .to_string();
    assert!(error.contains("version: preinstalled"), "{error}");
    // A GitHub expansion never sees the CircleCI image's problem.
    assert!(
        ruby_on("{}", &dir, "cimg/base:current")
            .unwrap()
            .expand("github")
            .is_ok()
    );
    // 3.4 matches a 3.4.x image; 3.4.1 doesn't match 3.4.10.
    let dir = project(&[APP[0], APP[1], (".ruby-version", "3.4\n")]);
    assert!(
        ruby_on("{}", &dir, "cimg/ruby:3.4.7")
            .unwrap()
            .expand("circleci")
            .is_ok()
    );
    let dir = project(APP);
    assert!(
        ruby_on("{}", &dir, "cimg/ruby:3.4.10")
            .unwrap()
            .expand("circleci")
            .is_err()
    );
    // Another engine needs the image's own Ruby.
    let error = ruby_on("{ version: preinstalled }", &dir, "jruby:9.4")
        .unwrap()
        .expand("circleci");
    assert!(error.is_ok());
}

#[test]
fn preinstalled_needs_no_image_check_but_github_needs_a_version_for_the_cache() {
    let dir = project(APP);
    let module = ruby_on("{ version: preinstalled }", &dir, "cimg/base:current").unwrap();
    assert!(module.expand("circleci").is_ok());
    let error = module.expand("github").unwrap_err().to_string();
    assert!(error.contains("set `cache: false`"), "{error}");
    let expansion = ruby("{ version: preinstalled, cache: false }", &dir)
        .unwrap()
        .expand("github")
        .unwrap();
    assert_eq!(
        summary(&expansion.before),
        ["Install gems: BUNDLE_FROZEN=true bundle install"]
    );
}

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

    let dir = project(&[
        APP[0],
        APP[1],
        (".ruby-version", "3.4.1"),
        (".tool-versions", "ruby 3.4.1\n"),
    ]);
    assert!(error(ruby("{}", &dir)).contains("both pin Ruby"));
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
