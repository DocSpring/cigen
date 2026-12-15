use super::{Language, join, language, loads, may_load};

fn ruby(source: &str, text: &str) -> Vec<String> {
    let found = loads(source, text, Language::Ruby, None);
    assert!(found.unresolved.is_empty(), "{found:?}");
    found.paths
}

fn shell(source: &str, text: &str) -> Vec<String> {
    loads(source, text, Language::Shell, None).paths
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
         require \"#{ENV['X']}/x\"\n\
         YAML.load 'config.yml'\n\
         autoload :Z, 'z'\n\
         load File.join(root, 'x.rb')\n\
         # require_relative 'commented'\n\
         =begin\nrequire_relative 'in_a_block'\n=end\n",
    );
    assert!(found.is_empty(), "{found:?}");
}

/// The other common ways to write a path from the file's place, and `require "./x"`.
#[test]
fn ruby_paths_built_from_the_files_place() {
    let found = ruby(
        "tools/a.rb",
        "require File.join(__dir__, 'lib', 'b')\n\
         require File.dirname(__FILE__) + '/lib/c'\n\
         require __dir__ + \"/lib/d\"\n\
         require_relative \"#{__dir__}/lib/e\"\n\
         require './lib/f'\n\
         autoload :G, './lib/g'\n",
    );
    for path in [
        "tools/lib/b.rb",
        "tools/lib/c.rb",
        "tools/lib/d.rb",
        "tools/lib/e.rb",
        "lib/f.rb",
        "tools/lib/f.rb",
        "lib/g.rb",
        "tools/lib/g.rb",
    ] {
        assert!(found.iter().any(|found| found == path), "{path}: {found:?}");
    }
}

/// A `require_relative` cigen can't read can only name a project file: unresolved, so the job's
/// hash is a value used once.
#[test]
fn a_require_relative_cigen_cant_read_is_unresolved() {
    let found = loads(
        "a/b.rb",
        "require_relative \"#{name}/x\"\nrequire_relative path\nrequire_relative 'ok'\n",
        Language::Ruby,
        None,
    );
    assert_eq!(found.paths, ["a/ok", "a/ok.rb"]);
    assert_eq!(found.unresolved.len(), 2, "{found:?}");
}

/// A load that climbs out of the project holds on to its `../`: the hasher counts it when it's still in
/// the repository.
#[test]
fn a_load_that_climbs_out_of_the_project_holds_its_climb() {
    assert_eq!(
        join("a", "../../shared/x.rb").as_deref(),
        Some("../shared/x.rb")
    );
    assert_eq!(join("", "..").as_deref(), Some(".."));
    assert_eq!(join("a/b", "../c").as_deref(), Some("a/c"));
    assert_eq!(join("a", "/etc/x"), None);
    assert_eq!(
        ruby("app/tools/r.rb", "require_relative '../../../shared/x'\n"),
        ["../shared/x", "../shared/x.rb"]
    );
    assert!(
        shell(
            "app/s/c.sh",
            ". \"$(dirname \"$0\")/../../../shared/lib.sh\"\n"
        ) == ["../shared/lib.sh"]
    );
}

/// A relative path from the working directory: the root, or any directory down to the file's.
#[test]
fn a_working_directory_path_counts_from_each_directory_down_to_the_file() {
    assert_eq!(
        shell("sub/dir/a.sh", ". ./lib.sh\n"),
        ["lib.sh", "sub/dir/lib.sh", "sub/lib.sh"]
    );
}

/// `$(dirname "$(realpath "$0")")` and the `readlink -f` form are the script's directory too.
#[test]
fn the_directory_of_the_scripts_resolved_path() {
    let found = shell(
        "s/ci/a.sh",
        ". \"$(dirname \"$(realpath \"$0\")\")/b.sh\"\n\
         . \"$(dirname \"$(readlink -f \"${BASH_SOURCE[0]}\")\")/../c.sh\"\n",
    );
    assert_eq!(found, ["s/c.sh", "s/ci/b.sh"]);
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
            "scripts/lib.sh",
            "scripts/scripts/env.sh",
            "scripts/x.sh",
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
    assert_eq!(found.paths, ["lib/shared/env.sh", "scripts/ci/env.sh"]);
}

/// #789: a backslash right after the name isn't a call (a regex that matches load calls), unless
/// it ends the line, which continues the call onto the next.
#[test]
fn a_regex_that_matches_load_calls_isnt_one() {
    for text in [
        "REQUIRE_RELATIVE = /^\\s*require_relative\\s+['\"]([^'\"]+)['\"]/\n",
        "LOAD = /\\bload\\b/\n",
        "x = text.scan(/require_relative\\(/)\n",
    ] {
        let found = loads("tools/loads.rb", text, Language::Ruby, None);
        assert!(
            found.paths.is_empty() && found.unresolved.is_empty(),
            "{text}: {found:?}"
        );
    }
}

#[test]
fn a_call_with_its_argument_right_after_the_name_still_loads() {
    for text in [
        "require_relative\"lib/x\"\n",
        "require_relative'lib/x'\n",
        "require_relative (\"lib/x\")\n",
    ] {
        assert_eq!(ruby("a/b.rb", text), ["a/lib/x", "a/lib/x.rb"], "{text}");
    }
}

/// A call cigen can't read stays unresolved, so the job runs: never dropped (a false skip).
#[test]
fn a_continued_or_percent_quoted_call_stays_unresolved() {
    for text in [
        "require_relative\\\n  \"lib/x\"\n",
        "require_relative\\\r\n  \"lib/x\"\r\n",
        "require_relative %q(lib/x)\n",
        "require_relative<<~P\nlib/x\nP\n",
    ] {
        let found = loads("a/b.rb", text, Language::Ruby, None);
        assert_eq!(found.unresolved.len(), 1, "{text:?}: {found:?}");
    }
}
