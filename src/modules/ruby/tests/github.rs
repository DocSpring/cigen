use super::*;
use crate::github_events::recording_event;
use crate::modules::ruby::expand::SETUP_RUBY;
use crate::modules::steps::{CACHE_RESTORE, CACHE_SAVE};

const KEY: &str = "ruby-v2-${{ runner.os }}-${{ runner.arch }}-${{ steps.ruby.outputs.os }}-${{ steps.ruby.outputs.ruby }}-${{ steps.ruby.outputs.groups }}-";

#[test]
fn github_caches_the_gems_and_saves_only_on_the_default_branch_under_a_trusted_trigger() {
    let dir = project(APP);
    let expansion = ruby("{}", &dir).unwrap().expand("github").unwrap();
    let before = summary(&expansion.before);
    assert_eq!(before.len(), 5, "{before:#?}");
    // The version file is in `path`, so setup-ruby reads it and the workflow doesn't pin it.
    assert_eq!(before[0], format!("Set up Ruby: {SETUP_RUBY} {{}}"));
    assert!(
        before[1].starts_with("Configure Bundler: {")
            && before[1].contains("echo \"BUNDLE_PATH=$PWD/vendor/bundle\"")
            && before[1].contains("} >> \"$GITHUB_ENV\""),
        "{}",
        before[1]
    );
    assert!(before[1].contains("echo 'BUNDLE_FROZEN=true'"));
    // Each file is written once (ShellCheck's SC2129, #584).
    assert_eq!(
        before[1].matches(">> \"$GITHUB_ENV\"").count(),
        1,
        "{}",
        before[1]
    );
    assert_eq!(
        before[1].matches(">> \"$GITHUB_OUTPUT\"").count(),
        1,
        "{}",
        before[1]
    );
    assert!(before[1].contains("echo \"ruby=$(ruby -e"), "{}", before[1]);
    assert!(before[1].contains("/etc/os-release"), "{}", before[1]);
    assert!(
        before[1].contains(
            "echo \"groups=$({ printf '%s\\n' \"BUNDLE_WITHOUT=${BUNDLE_WITHOUT:-} BUNDLE_WITH=${BUNDLE_WITH:-} BUNDLE_ONLY=${BUNDLE_ONLY:-}\"; (cd . && cat \"${BUNDLE_APP_CONFIG:-.bundle}/config\") 2>/dev/null || true; } | cksum | cut -d ' ' -f 1)\""
        ),
        "the key names the groups the job's own env sets\n{}",
        before[1]
    );
    let key = format!("{KEY}${{{{ hashFiles('Gemfile.lock') }}}}");
    assert_eq!(
        before[2],
        format!(
            "Restore gems: {CACHE_RESTORE} {{\"key\":\"{key}\",\"path\":\"vendor/bundle\",\"restore-keys\":\"{KEY}\"}}"
        )
    );
    assert_eq!(before[3], "Install gems: bundle install && bundle clean");
    assert_eq!(
        before[4],
        format!(
            "Save gems: {CACHE_SAVE} {{\"key\":\"{key}\",\"path\":\"vendor/bundle\"}} if (github.event_name == 'schedule' || github.ref == format('refs/heads/{{0}}', github.event.repository.default_branch)) && {} && steps.ruby_gems.outputs.cache-hit != 'true'",
            recording_event()
        )
    );
    assert!(expansion.after.is_empty());
}

/// `save_branch` names the branch that saves; `"*"` lets every branch save, still only under a
/// trusted trigger. On CircleCI the keys name a branch, so `"*"` is refused there.
#[test]
fn github_saves_gems_only_on_save_branch() {
    let dir = project(APP);
    let save = |params: &str| {
        let expansion = ruby(params, &dir).unwrap().expand("github").unwrap();
        summary(&expansion.before)[4].clone()
    };
    let tail = format!(
        "{} && steps.ruby_gems.outputs.cache-hit != 'true'",
        recording_event()
    );
    assert!(
        save("{ save_branch: release/1 }").ends_with(&format!(
            " if github.ref == 'refs/heads/release/1' && {tail}"
        )),
        "{}",
        save("{ save_branch: release/1 }")
    );
    assert!(
        save("{ save_branch: '*' }").ends_with(&format!("}} if {tail}")),
        "{}",
        save("{ save_branch: '*' }")
    );
    let Err(circleci) = ruby_on("{ save_branch: '*' }", &dir, "cimg/ruby:3.4.1")
        .unwrap()
        .expand("circleci")
    else {
        panic!("CircleCI must refuse `save_branch: \"*\"`");
    };
    let circleci = format!("{circleci:#}");
    assert!(circleci.contains("is for GitHub Actions"), "{circleci}");
    let refused = error(ruby("{ save_branch: refs/heads/main }", &dir));
    assert!(refused.contains("must be a branch name"), "{refused}");
}

#[test]
fn github_pins_a_version_setup_ruby_would_not_find() {
    // The version file is at the root, outside setup-ruby's working directory.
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
    let before = summary(&expansion.before);
    assert_eq!(
        before[0],
        format!(
            "Set up Ruby: {SETUP_RUBY} {{\"ruby-version\":\"3.3.6\",\"working-directory\":\"api\"}}"
        )
    );
    assert!(
        before[1].contains("echo 'BUNDLE_WITHOUT=development:test'"),
        "{}",
        before[1]
    );
    assert!(!before[1].contains("ruby -e"), "no cache, no key");
    assert_eq!(before[2], "Install gems: cd api && bundle install");
    assert_eq!(before.len(), 3, "{before:#?}");

    let dir = project(&[APP[0], APP[1]]);
    let expansion = ruby("{ version: '3.4' }", &dir)
        .unwrap()
        .expand("github")
        .unwrap();
    assert_eq!(
        summary(&expansion.before)[0],
        format!("Set up Ruby: {SETUP_RUBY} {{\"ruby-version\":\"3.4\"}}")
    );
}

#[test]
fn github_keys_the_cache_by_path_and_groups() {
    let dir = project(&[
        ("api/Gemfile", "source 'https://rubygems.org'\n"),
        ("api/Gemfile.lock", "GEM\n"),
        ("api/.ruby-version", "3.4.1\n"),
    ]);
    let expansion = ruby("{ path: api, without: [development] }", &dir)
        .unwrap()
        .expand("github")
        .unwrap();
    let before = summary(&expansion.before);
    let prefix = "ruby-v2-${{ runner.os }}-${{ runner.arch }}-${{ steps.ruby_api.outputs.os }}-${{ steps.ruby_api.outputs.ruby }}-${{ steps.ruby_api.outputs.groups }}-";
    assert!(
        before[1].contains(
            "printf '%s\\n' \"BUNDLE_WITHOUT=development BUNDLE_WITH=${BUNDLE_WITH:-} BUNDLE_ONLY=${BUNDLE_ONLY:-}\""
        ),
        "the module's own groups go in the key as set\n{}",
        before[1]
    );
    assert!(
        before[2].contains(&format!(
            "\"key\":\"{prefix}${{{{ hashFiles('api/Gemfile.lock') }}}}\",\"path\":\"api/vendor/bundle\""
        )),
        "{}",
        before[2]
    );
    assert!(
        before[4].ends_with("steps.ruby_gems_api.outputs.cache-hit != 'true'"),
        "{}",
        before[4]
    );
}

#[test]
fn github_preinstalled_ruby_skips_setup_ruby_and_still_caches() {
    let dir = project(&[APP[0], APP[1]]);
    let expansion = ruby("{ version: preinstalled }", &dir)
        .unwrap()
        .expand("github")
        .unwrap();
    let before = summary(&expansion.before);
    assert!(before[0].starts_with("Configure Bundler:"), "{before:#?}");
    assert!(before[1].starts_with("Restore gems:"), "{before:#?}");
    let expansion = ruby("{ version: preinstalled, cache: false }", &dir)
        .unwrap()
        .expand("github")
        .unwrap();
    let before = summary(&expansion.before);
    assert_eq!(before.len(), 2, "{before:#?}");
    assert_eq!(before[1], "Install gems: bundle install");
}
