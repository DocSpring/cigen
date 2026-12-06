//! Every example in GitHub's "Filter pattern cheat sheet" (workflow syntax reference), and the
//! rules it states, as tests of the matcher.

use cigen_filterpattern::{Pattern, Patterns};

fn list(patterns: &[&str]) -> Patterns {
    Patterns::parse(patterns.iter().copied()).unwrap()
}

#[track_caller]
fn matches(pattern: &str, yes: &[&str], no: &[&str]) {
    let parsed = Pattern::parse(pattern).unwrap();
    for name in yes {
        assert!(
            parsed.is_match(name),
            "`{pattern}` ({}) must match `{name}`",
            parsed.regex()
        );
    }
    for name in no {
        assert!(
            !parsed.is_match(name),
            "`{pattern}` ({}) must not match `{name}`",
            parsed.regex()
        );
    }
}

#[test]
fn the_branch_and_tag_table() {
    matches(
        "feature/*",
        &["feature/my-branch", "feature/your-branch"],
        &["feature/beta-a/my-branch", "feature", "my-feature/x"],
    );
    matches(
        "feature/**",
        &[
            "feature/beta-a/my-branch",
            "feature/your-branch",
            "feature/mona/the/octocat",
        ],
        &["features/x", "other/feature/x"],
    );
    matches("main", &["main"], &["main2", "xmain", "Main"]);
    matches(
        "releases/mona-the-octocat",
        &["releases/mona-the-octocat"],
        &["releases/mona-the-octocat/x"],
    );
    matches("*", &["main", "releases"], &["all/the/branches"]);
    matches("**", &["all/the/branches", "every/tag", "main"], &[]);
    matches(
        "*feature",
        &["mona-feature", "feature", "ver-10-feature"],
        &["a/feature", "feature-x"],
    );
    matches("v2*", &["v2", "v2.0", "v2.9"], &["v1.0", "v2/x"]);
    matches(
        "v[12].[0-9]+.[0-9]+",
        &["v1.10.1", "v2.0.0"],
        &["v3.0.0", "v1..1", "v1.x.1", "v1.0", "v1.0.0-rc1"],
    );
}

#[test]
fn the_path_table() {
    matches("*", &["README.md", "server.rb"], &["docs/README.md"]);
    matches("*.jsx?", &["page.js", "page.jsx"], &["page.jsxx", "page.j"]);
    matches("**", &["all/the/files.md"], &[]);
    matches("*.js", &["app.js", "index.js"], &["js/index.js"]);
    matches(
        "**.js",
        &["index.js", "js/index.js", "src/js/app.js"],
        &["index.jsx"],
    );
    matches(
        "docs/*",
        &["docs/README.md", "docs/file.txt"],
        &["docs/mona/octocat.txt"],
    );
    matches(
        "docs/**",
        &["docs/README.md", "docs/mona/octocat.txt"],
        &["README.md"],
    );
    matches(
        "docs/**/*.md",
        &[
            "docs/README.md",
            "docs/mona/hello-world.md",
            "docs/a/markdown/file.md",
        ],
        &["docs/a/file.txt", "README.md"],
    );
    matches(
        "**/docs/**",
        &[
            "docs/hello.md",
            "dir/docs/my-file.txt",
            "space/docs/plan/space.doc",
        ],
        &["mydocs/x", "docs"],
    );
    matches(
        "**/README.md",
        &["README.md", "js/README.md"],
        &["README.mdx", "xREADME.md"],
    );
    matches(
        "**/*src/**",
        &["a/src/app.js", "my-src/code/js/app.js"],
        &["src.js", "a/srcs/x"],
    );
    matches(
        "**/*-post.md",
        &["my-post.md", "path/their-post.md"],
        &["post.md"],
    );
    matches(
        "**/migrate-*.sql",
        &[
            "migrate-10909.sql",
            "db/migrate-v1.0.sql",
            "db/sept/migrate-v1.sql",
        ],
        &["db/migrate.sql"],
    );
}

#[test]
fn a_negative_pattern_excludes_what_an_earlier_one_matched() {
    let patterns = list(&["*.md", "!README.md"]);
    assert!(patterns.is_match("hello.md"));
    assert!(!patterns.is_match("README.md"));
    assert!(!patterns.is_match("docs/hello.md"));
}

#[test]
fn a_later_positive_pattern_includes_it_again() {
    let patterns = list(&["*.md", "!README.md", "README*"]);
    assert!(patterns.is_match("hello.md"));
    assert!(patterns.is_match("README.md"));
    assert!(patterns.is_match("README.doc"));
}

#[test]
fn order_matters() {
    // A negative pattern first excludes nothing: nothing matched before it.
    let patterns = list(&["!release/old", "release/*"]);
    assert!(patterns.is_match("release/old"));
    let patterns = list(&["release/*", "!release/old"]);
    assert!(!patterns.is_match("release/old"));
    assert!(patterns.is_match("release/new"));
}

#[test]
fn a_list_of_only_negative_patterns_is_an_error() {
    let error = Patterns::parse(["!main"]).unwrap_err().to_string();
    assert!(
        error.contains("at least one pattern without `!`"),
        "{error}"
    );
}

#[test]
fn an_exclamation_mark_after_the_start_is_a_plain_character() {
    matches("a!b", &["a!b"], &["ab"]);
}

#[test]
fn a_backslash_makes_the_next_character_literal() {
    matches(r"v1\+", &["v1+"], &["v1", "v11"]);
    matches(r"a\*b", &["a*b"], &["axb"]);
    matches(r"\!x", &["!x"], &["x"]);
    let pattern = Pattern::parse(r"\!x").unwrap();
    assert!(!pattern.is_negated());
}

#[test]
fn regex_characters_are_literal() {
    matches(
        "v1.0(rc)|x^$",
        &["v1.0(rc)|x^$"],
        &["v1x0(rc)|x^$", "v1.0rc"],
    );
}

#[test]
fn a_bracket_takes_alphanumerics_and_their_ranges() {
    matches("[CB]at", &["Cat", "Bat"], &["Hat", "cat", "CBat"]);
    matches("[1-2]00", &["100", "200"], &["300"]);
    matches("[0-9a-z]", &["5", "q"], &["Q", "-"]);
}

#[test]
fn question_mark_and_plus_repeat_the_bracket_or_character_before_them() {
    matches("ab?c", &["ac", "abc"], &["abbc"]);
    matches("ab+c", &["abc", "abbbc"], &["ac"]);
    matches("[0-9]+", &["1", "123"], &[""]);
}

#[test]
fn what_the_rules_dont_define_is_refused() {
    for (pattern, says) in [
        ("", "empty"),
        ("!", "empty"),
        ("?a", "must follow a character"),
        ("a*?", "must follow a character"),
        ("a**+", "must follow a character"),
        ("a??", "must follow a character"),
        ("a+?", "must follow a character"),
        ("***", "three or more"),
        ("a[", "isn't closed"),
        ("a[]", "empty"),
        ("[a-Z]", "a-z, A-Z or 0-9"),
        ("[9-0]", "a-z, A-Z or 0-9"),
        ("[_-]", "letters and digits"),
        ("[^a]", "letters and digits"),
        ("[!a]", "letters and digits"),
        ("a\\", "ends with `\\`"),
    ] {
        let error = Pattern::parse(pattern)
            .map(|parsed| format!("parsed as {}", parsed.regex()))
            .unwrap_err_or_ok();
        assert!(error.contains(says), "`{pattern}`: {error}");
    }
}

trait ErrOrOk {
    fn unwrap_err_or_ok(self) -> String;
}

impl<E: std::fmt::Display> ErrOrOk for Result<String, E> {
    fn unwrap_err_or_ok(self) -> String {
        match self {
            Ok(parsed) => parsed,
            Err(error) => error.to_string(),
        }
    }
}

#[test]
fn the_regex_is_anchored_and_portable() {
    // CircleCI's `matches` takes this regex too, so it stays within syntax Java and Rust share.
    let pattern = Pattern::parse("release/**/v[0-9]+.*").unwrap();
    assert_eq!(pattern.regex(), r"^release/(?s:.*/)?v[0-9]+\.[^/]*$");
}

#[test]
fn double_star_crosses_line_breaks_as_single_star_does() {
    // Rust's `.` skips `\n`, and Java's skips `\r`, U+0085, U+2028 and U+2029 too.
    for name in ["a\nb", "a\rb", "a\u{85}b", "a\u{2028}b", "a\u{2029}b"] {
        matches("a*b", &[name], &[]);
        matches("a**b", &[name], &[]);
        matches("**", &[name], &[]);
    }
    matches("x/**/y", &["x/a\u{2028}/y", "x/a\n/y"], &[]);
}

#[test]
fn a_double_star_slash_is_optional_only_where_a_part_starts() {
    matches("a/**/b", &["a/b", "a/x/b", "a/x/y/b"], &["ab", "a/xb"]);
    matches("**/b", &["b", "x/b"], &["xb"]);
    matches("a**/b", &["ax/b", "a/b", "ax/y/b"], &["ab", "axb"]);
    matches("release**/x", &["release/x", "release-1/x"], &["releasex"]);
}

#[test]
fn a_double_exclamation_mark_is_refused() {
    let error = Pattern::parse("!!a").unwrap_err().to_string();
    assert!(error.contains("`!!`"), "{error}");
    matches("!\\!a", &["!a"], &["a"]);
    assert!(Pattern::parse("!\\!a").unwrap().is_negated());
}
