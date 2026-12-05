use super::{check_separators, globs, slash};
use std::path::Path;

#[test]
fn a_windows_separator_is_refused_and_an_escape_is_not() {
    for pattern in [
        r"docs\guide",
        r"docs\**",
        r"docs/guide\b.md",
        r"src\",
        r"docs\\guide",
        r"docs/guide\\",
    ] {
        let error = check_separators(pattern).unwrap_err().to_string();
        assert!(
            error.contains("separate directories with `/`"),
            "{pattern}: {error}"
        );
        assert!(globs(pattern).is_err(), "{pattern}");
    }
    assert!(
        check_separators(r"docs\guide")
            .unwrap_err()
            .to_string()
            .contains("(`docs/guide`)")
    );
    for pattern in [r"a\*.md", r"a\?", r"\[x\]", r"\{a\}", "docs/**"] {
        check_separators(pattern).unwrap_or_else(|error| panic!("{pattern}: {error}"));
    }
}

#[test]
fn escapes_reach_git_as_classes() {
    assert_eq!(super::git_glob(r"docs/\[x\].md"), "docs/[[]x[]].md");
    assert_eq!(super::git_glob(r"a\*b\?"), "a[*]b[?]");
    assert_eq!(super::git_glob(r"\{a\}"), "{a}");
    assert_eq!(super::git_glob("docs/**"), "docs/**");
}

#[test]
fn slash_joins_components_with_slashes() {
    assert_eq!(slash(Path::new("docs/guide/b.md")), "docs/guide/b.md");
    assert_eq!(slash(Path::new("README.md")), "README.md");
    // On Linux and macOS a backslash is part of a name.
    #[cfg(unix)]
    assert_eq!(slash(Path::new("odd\\name/b.md")), "odd\\name/b.md");
    #[cfg(windows)]
    assert_eq!(slash(Path::new("docs\\guide\\b.md")), "docs/guide/b.md");
}

#[test]
fn globs_follow_gitignore() {
    let cases = [
        ("*.md", "**/*.md"),
        ("/*.md", "*.md"),
        ("./*.md", "*.md"),
        ("docs/*.md", "docs/*.md"),
        ("/docs/", "docs"),
        ("docs/", "**/docs"),
        ("Cargo.lock", "**/Cargo.lock"),
        ("src/**", "src/**"),
    ];
    for (pattern, expected) in cases {
        let [glob, under] = globs(pattern).unwrap();
        assert_eq!(glob, expected, "{pattern}");
        assert_eq!(under, format!("{expected}/**"), "{pattern}");
    }
    assert!(globs("/").is_err());
}
