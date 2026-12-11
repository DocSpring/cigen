//! Brace alternatives in a glob (`src/{a,b}/**`), read as globset reads them: each group stands
//! for its comma-separated alternatives, one of which may be empty (`{,.}env`). git's glob
//! pathspecs have none, so a pattern goes to `git ls-files` as one pathspec per alternative
//! (#687): before, `src/{a,b}/**` matched nothing and a job hashed without those files.
//!
//! As in globset, `\{`, `\}` and `\,` are the plain characters, so is any of them inside a
//! character class (`[{]`), a comma outside a group is a plain comma, and a group inside another
//! is refused, as is a brace without its pair.

use anyhow::{Result, bail};

/// The most patterns one glob may stand for: `{a,b}/{c,d}` is four, and each is a pathspec on
/// git's command line.
const MOST: usize = 1024;

/// The patterns `glob`'s brace groups stand for, in order; `glob` itself when it has none.
pub(super) fn expand(glob: &str) -> Result<Vec<String>> {
    let mut patterns = Vec::new();
    expand_into(glob, glob, &mut patterns)?;
    Ok(patterns)
}

fn expand_into(whole: &str, glob: &str, out: &mut Vec<String>) -> Result<()> {
    let Some(group) = first_group(whole, glob)? else {
        if out.len() == MOST {
            bail!(
                "`{whole}` stands for more than {MOST} patterns through its braces: split it into \
                 several patterns, or list the directories it means"
            );
        }
        out.push(glob.to_string());
        return Ok(());
    };
    let (before, after) = (&glob[..group.open], &glob[group.close + 1..]);
    for (start, end) in group.alternatives {
        expand_into(whole, &format!("{before}{}{after}", &glob[start..end]), out)?;
    }
    Ok(())
}

/// A brace group: where it opens and closes, and each alternative's byte range.
struct Group {
    open: usize,
    close: usize,
    alternatives: Vec<(usize, usize)>,
}

/// The first brace group in `glob` (a pattern `whole` expands to), or `None` when it has none.
fn first_group(whole: &str, glob: &str) -> Result<Option<Group>> {
    let mut group: Option<Group> = None;
    let mut start = 0;
    let mut chars = glob.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '[' => {
                // A class runs to its first `]` after its first character (`[]a]`, `[!]a]`);
                // a `[` nothing closes is a plain one.
                let mut body = at + 1;
                if glob[body..].starts_with(['!', '^']) {
                    body += 1;
                }
                let Some(first) = glob[body..].chars().next() else {
                    continue;
                };
                let from = body + first.len_utf8();
                let Some(end) = glob[from..].find(']') else {
                    continue;
                };
                let close = from + end;
                while chars.next_if(|(next, _)| *next <= close).is_some() {}
            }
            // A GitHub expression (`src/${{ matrix.os }}/**`) is a matrix value still to be put
            // in, not a group: the instance's pattern is expanded once it is.
            '$' if glob[at..].starts_with("${{") => {
                if let Some(end) = glob[at + 3..].find("}}") {
                    let close = at + 3 + end + 1;
                    while chars.next_if(|(next, _)| *next <= close).is_some() {}
                }
            }
            '{' if group.is_some() => bail!(
                "`{whole}` has a brace group inside another, which cigen's globs can't read: write \
                 the alternatives out in one group, or as separate patterns"
            ),
            '{' => {
                group = Some(Group {
                    open: at,
                    close: 0,
                    alternatives: Vec::new(),
                });
                start = at + 1;
            }
            ',' => {
                if let Some(group) = group.as_mut() {
                    group.alternatives.push((start, at));
                    start = at + 1;
                }
            }
            '}' => {
                let Some(mut found) = group.take() else {
                    // `docs\{guide}` is a Windows path far more often than an escape.
                    super::checks::check_matched(whole, &[])?;
                    bail!(
                        "`{whole}` has a `}}` without a `{{` before it: write `\\}}` for a brace in a \
                         file name"
                    );
                };
                found.alternatives.push((start, at));
                found.close = at;
                return Ok(Some(found));
            }
            _ => {}
        }
    }
    if group.is_some() {
        bail!("`{whole}` has a `{{` that no `}}` closes: write `\\{{` for a brace in a file name");
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::expand;

    fn ok(glob: &str) -> Vec<String> {
        expand(glob).unwrap()
    }

    #[test]
    fn each_group_stands_for_its_alternatives() {
        assert_eq!(ok("src/**"), ["src/**"]);
        assert_eq!(ok("src/{a,b}/**"), ["src/a/**", "src/b/**"]);
        assert_eq!(ok("{,.}env"), ["env", ".env"]);
        assert_eq!(ok("{a}"), ["a"]);
        assert_eq!(
            ok("{a,b}/{c,d}.rs"),
            ["a/c.rs", "a/d.rs", "b/c.rs", "b/d.rs"]
        );
        assert_eq!(ok("a,b/{x,y}"), ["a,b/x", "a,b/y"]);
    }

    #[test]
    fn escaped_braces_and_classes_are_plain() {
        assert_eq!(ok(r"src/\{a,b\}"), [r"src/\{a,b\}"]);
        assert_eq!(ok("src/[{]x[}]"), ["src/[{]x[}]"]);
        assert_eq!(ok("[]{]/{a,b}"), ["[]{]/a", "[]{]/b"]);
        assert_eq!(ok("[!}]/{a,b}"), ["[!}]/a", "[!}]/b"]);
        assert_eq!(ok(r"{a\,b,c}"), [r"a\,b", "c"]);
        assert_eq!(ok("x[/{a,b}"), ["x[/a", "x[/b"]);
        assert_eq!(ok("[é{]/{a,b}"), ["[é{]/a", "[é{]/b"]);
    }

    #[test]
    fn a_github_expression_is_not_a_group() {
        assert_eq!(ok("src/${{ matrix.os }}/**"), ["src/${{ matrix.os }}/**"]);
        assert_eq!(
            ok("${{matrix.a}}/{x,y}"),
            ["${{matrix.a}}/x", "${{matrix.a}}/y"]
        );
        assert!(expand("src/${{ matrix.os").is_err());
    }

    #[test]
    fn nested_or_unpaired_braces_are_refused() {
        for glob in ["{a,{b,c}}", "src/{a", "src/a}", "{a}}"] {
            let error = expand(glob).unwrap_err().to_string();
            assert!(error.contains(glob), "{glob}: {error}");
        }
        let windows = expand(r"docs\{guide}").unwrap_err().to_string();
        assert!(
            windows.contains("separate directories with `/`"),
            "{windows}"
        );
        assert!(expand(&"{a,b}".repeat(11)).is_err());
        assert_eq!(expand(&"{a,b}".repeat(10)).unwrap().len(), 1024);
    }
}
