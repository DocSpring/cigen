use super::*;

fn circleci(params: &str, dir: &TempDir, image: &str) -> Result<Vec<String>> {
    let expansion = ruby_on(params, dir, image).unwrap().expand("circleci")?;
    assert!(
        expansion.after.is_empty(),
        "the gems are saved right after the install"
    );
    Ok(summary(&expansion.before))
}

fn image_error(params: &str, dir: &TempDir, image: &str) -> String {
    format!("{:#}", circleci(params, dir, image).unwrap_err())
}

#[test]
fn circleci_keys_the_gem_cache_by_ruby_os_groups_branch_and_lockfile() {
    let dir = project(APP);
    let before = circleci("{}", &dir, "cimg/ruby:3.4.1").unwrap();
    assert_eq!(before.len(), 4, "{before:#?}");
    for expected in [
        "echo \"export BUNDLE_PATH=\\\"$PWD/vendor/bundle\\\"\" >> \"$BASH_ENV\"",
        "echo 'export BUNDLE_FROZEN=true' >> \"$BASH_ENV\"",
        "mkdir -p \"${MOCKCI_TMP:-/tmp}/cigen/ruby\"\n",
        "RUBY_PLATFORM'; echo; cat /etc/os-release 2>/dev/null | cksum | cut -d ' ' -f 1; \
         { printf '%s\\n' \"BUNDLE_WITHOUT=${BUNDLE_WITHOUT:-} BUNDLE_WITH=${BUNDLE_WITH:-} \
         BUNDLE_ONLY=${BUNDLE_ONLY:-}\"; (cd . && cat \"${BUNDLE_APP_CONFIG:-.bundle}/config\") \
         2>/dev/null || true; }; } > \"${MOCKCI_TMP:-/tmp}/cigen/ruby/ruby-key\"",
    ] {
        assert!(before[0].contains(expected), "{expected}\n{}", before[0]);
    }
    let prefix = "ruby-v2-{{ arch }}-{{ checksum \"/tmp/cigen/ruby/ruby-key\" }}-";
    let lock = "{{ checksum \"Gemfile.lock\" }}";
    assert_eq!(
        before[1],
        format!("restore: {prefix}{{{{ .Branch }}}}~{lock} | {prefix}main~{lock} | {prefix}main~")
    );
    assert_eq!(before[2], "Install gems: bundle install && bundle clean");
    assert_eq!(
        before[3],
        format!("save: {prefix}{{{{ .Branch }}}}~{lock} vendor/bundle")
    );
}

#[test]
fn circleci_in_a_subdirectory_installs_and_caches_there() {
    let dir = project(&[
        ("api/gems.rb", "source 'https://rubygems.org'\n"),
        ("api/gems.locked", "GEM\n"),
        ("api/.ruby-version", "ruby-3.4.1\n"),
    ]);
    let before = circleci(
        "{ path: api, without: [development], save_branch: release/stable }",
        &dir,
        "ruby:3.4.1-slim",
    )
    .unwrap();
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
        before[0].contains(
            "printf '%s\\n' \"BUNDLE_WITHOUT=development BUNDLE_WITH=${BUNDLE_WITH:-} \
             BUNDLE_ONLY=${BUNDLE_ONLY:-}\"; (cd api && cat \"${BUNDLE_APP_CONFIG:-.bundle}/config\") \
             2>/dev/null || true; }; } > \"${MOCKCI_TMP:-/tmp}/cigen/ruby/api/ruby-key\""
        ),
        "{}",
        before[0]
    );
    assert!(
        before[1].contains("}}-release/stable~{{ checksum \"api/gems.locked\" }}"),
        "{}",
        before[1]
    );
    assert_eq!(
        before[2],
        "Install gems: cd api && bundle install && bundle clean"
    );
    assert!(before[3].ends_with(" api/vendor/bundle"), "{}", before[3]);
}

#[test]
fn circleci_without_install_adds_nothing() {
    let dir = project(APP);
    let before = circleci("{ install: false, cache: false }", &dir, "cimg/ruby:3.4.1").unwrap();
    assert!(before.is_empty(), "{before:#?}");
    let before = circleci("{ cache: false }", &dir, "cimg/ruby:3.4.1").unwrap();
    assert_eq!(before.len(), 2, "{before:#?}");
    assert_eq!(before[1], "Install gems: bundle install");
}

#[test]
fn circleci_needs_an_image_tag_with_an_exact_ruby_within_the_pin() {
    let dir = project(APP);
    for image in [
        "cimg/ruby:3.4.1",
        "cimg/ruby:3.4.1-browsers",
        "ruby:3.4.1-slim",
        "docker.io/library/ruby:3.4.1",
    ] {
        assert!(circleci("{}", &dir, image).is_ok(), "{image}");
    }
    let error = image_error("{}", &dir, "cimg/ruby:3.3.6");
    assert!(error.contains("doesn't have Ruby `3.4.1`"), "{error}");
    assert!(error.contains("`cimg/ruby:3.4.1`"), "{error}");
    // 3.4.1 doesn't match 3.4.10.
    assert!(image_error("{}", &dir, "cimg/ruby:3.4.10").contains("doesn't have Ruby"));
    let error = image_error("{}", &dir, "");
    assert!(error.contains("the job has none"), "{error}");
    let error = image_error("{}", &dir, "cimg/base:current");
    assert!(error.contains("version: preinstalled"), "{error}");
    // A GitHub expansion never sees the CircleCI image's problem.
    assert!(
        ruby_on("{}", &dir, "cimg/base:current")
            .unwrap()
            .expand("github")
            .is_ok()
    );

    // A loose pin takes any exact release within it, never a moving tag.
    let dir = project(&[APP[0], APP[1], (".ruby-version", "3.4\n")]);
    assert!(circleci("{}", &dir, "cimg/ruby:3.4.7").is_ok());
    for image in [
        "cimg/ruby:3.4",
        "ruby:3.4",
        "ruby:3.4-slim",
        "ruby",
        "ruby:3",
    ] {
        let error = image_error("{}", &dir, image);
        assert!(
            error.contains("moves to each new patch release")
                || error.contains("doesn't have Ruby"),
            "{image}: {error}"
        );
        assert!(error.contains(":3.4.<patch>`"), "{image}: {error}");
    }
    // A digest pins the image, so its tag only has to match.
    assert!(circleci("{}", &dir, "cimg/ruby:3.4@sha256:0123abcd").is_ok());

    // Another engine needs the image's own Ruby.
    assert!(circleci("{ version: preinstalled }", &dir, "jruby:9.4").is_ok());
}
