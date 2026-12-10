use super::{Language, language, loads, may_load};

fn ruby(source: &str, text: &str) -> Vec<String> {
    loads(source, text, Language::Ruby, None)
}

fn shell(source: &str, text: &str) -> Vec<String> {
    loads(source, text, Language::Shell, None)
}

#[test]
fn files_are_read_by_extension_or_shebang() {
    assert!(may_load("tools/report.rb"));
    assert!(may_load("scripts/check.sh"));
    assert!(may_load("bin/setup"));
    assert!(may_load(".envrc"));
    assert!(!may_load("docs/index.md"));
    assert!(!may_load("src/main.rs"));
    assert_eq!(language("lib/tasks/x.rake", ""), Some(Language::Ruby));
    assert_eq!(language("a.bash", ""), Some(Language::Shell));
    assert_eq!(
        language("bin/setup", "#!/usr/bin/env ruby\n"),
        Some(Language::Ruby)
    );
    assert_eq!(
        language("ci/check", "#!/bin/sh -eu\n"),
        Some(Language::Shell)
    );
    assert_eq!(
        language("ci/check", "#!/usr/bin/env -S bash -e\n"),
        Some(Language::Shell)
    );
    assert_eq!(language("ci/check", "#!/usr/bin/env python3\n"), None);
    assert_eq!(language("ci/check", "echo hi\n"), None);
    // An extension wins over a `#!` line.
    assert_eq!(language("x.md", "#!/bin/sh\n"), None);
}

#[test]
fn ruby_require_relative_is_from_the_file_and_adds_rb() {
    let found = ruby(
        "tools/report.rb",
        "require_relative \"lib/format\"\nrequire_relative('../shared/x.rb')\n",
    );
    assert_eq!(
        found,
        ["shared/x.rb", "tools/lib/format", "tools/lib/format.rb"]
    );
}

#[test]
fn ruby_load_counts_from_the_root_and_from_the_file() {
    let found = ruby("tools/a.rb", "load 'tasks/build.rake'\n");
    assert_eq!(found, ["tasks/build.rake", "tools/tasks/build.rake"]);
}

#[test]
fn ruby_expand_path_from_dir_and_file() {
    let found = ruby(
        "lib/tools/a.rb",
        "load File.expand_path('b.rb', __dir__)\n\
         require File.expand_path(\"../c\", __FILE__)\n\
         require File.expand_path('d', File.dirname(__FILE__))\n",
    );
    assert_eq!(
        found,
        [
            "lib/tools/b.rb",
            "lib/tools/c",
            "lib/tools/c.rb",
            "lib/tools/d",
            "lib/tools/d.rb"
        ]
    );
}

#[test]
fn ruby_reads_nothing_it_cant_resolve() {
    let found = ruby(
        "a/b.rb",
        "require 'json'\n\
         require_relative \"#{name}/x\"\n\
         require_relative File.join(__dir__, 'y')\n\
         YAML.load 'config.yml'\n\
         autoload :Z, 'z'\n\
         require_relative '../../outside'\n\
         # require_relative 'commented'\n\
         =begin\nrequire_relative 'in_a_block'\n=end\n",
    );
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn shell_dot_and_source_with_literal_paths() {
    let found = shell(
        "scripts/ci/check",
        ". scripts/env.sh\nset -e; source lib.sh && echo ok\nif true; then . ./x.sh; fi\n",
    );
    assert_eq!(
        found,
        [
            "lib.sh",
            "scripts/ci/lib.sh",
            "scripts/ci/scripts/env.sh",
            "scripts/ci/x.sh",
            "scripts/env.sh",
            "x.sh"
        ]
    );
}

#[test]
fn shell_paths_from_the_scripts_directory() {
    let found = shell(
        "scripts/ci/check",
        "source \"$(dirname \"$0\")/../shared/common.sh\"\n\
         . \"${0%/*}/a.sh\"\n\
         . $(dirname -- \"${BASH_SOURCE[0]}\")/b.sh\n\
         . \"$(cd \"$(dirname \"$0\")/..\" && pwd)/c.sh\"\n\
         . \"$(realpath \"$(dirname \"$0\")\"/..)\"/d.sh\n",
    );
    assert_eq!(
        found,
        [
            "scripts/c.sh",
            "scripts/ci/a.sh",
            "scripts/ci/b.sh",
            "scripts/d.sh",
            "scripts/shared/common.sh"
        ]
    );
}

#[test]
fn shell_variables_holding_the_scripts_directory() {
    let found = shell(
        "scripts/docker/build",
        "SCRIPT_DIR=\"$(cd \"$(dirname \"${BASH_SOURCE[0]}\")\" && pwd)\"\n\
         ROOT_DIR=\"$(cd \"$(dirname \"$0\")/../..\" >/dev/null 2>&1 && pwd)\"\n\
         source \"$SCRIPT_DIR/hashes.sh\"\n\
         . \"${ROOT_DIR}/scripts/env.sh\"\n\
         OTHER=$HOME\n\
         . \"$OTHER/x.sh\"\n",
    );
    assert_eq!(found, ["scripts/docker/hashes.sh", "scripts/env.sh"]);
}

#[test]
fn a_reassigned_variable_stops_counting() {
    let found = shell("s/a.sh", "D=$(dirname \"$0\")\nD=/opt/lib\n. \"$D/x.sh\"\n");
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn shell_reads_nothing_it_cant_resolve() {
    let found = shell(
        "s/a.sh",
        ". \"$HOME/.cargo/env\"\n\
         source /etc/os-release\n\
         . \"$LIB\"\n\
         # . commented.sh\n\
         echo . not-a-command.sh\n\
         . ../../../outside.sh\n\
         . lib/*.sh\n",
    );
    assert!(found.is_empty(), "{found:?}");
}

/// In a file another script sourced, `$0` is that script: both directories count.
#[test]
fn a_sourced_files_dollar_zero_is_also_the_entry_script() {
    let found = loads(
        "lib/shared/common.sh",
        ". \"$(dirname \"$0\")/env.sh\"\n",
        Language::Shell,
        Some("scripts/ci"),
    );
    assert_eq!(found, ["lib/shared/env.sh", "scripts/ci/env.sh"]);
}
