//! What many patterns match over one listing, in as few passes as there can be: one combined
//! glob set per pass (exact, then ignoring case), each pattern's result kept, so a pattern
//! several jobs share is matched once. The case-ignoring pass runs only for the patterns that
//! need it.

use super::super::{braces::expanded, gitlinks, globs};
use globset::{GlobBuilder, GlobSetBuilder};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

/// What one pattern matches: as written, and, once asked for, ignoring case.
#[derive(Clone, Default)]
pub(super) struct Matched {
    pub exact: Arc<BTreeSet<String>>,
    pub icase: Option<Arc<BTreeSet<String>>>,
}

/// Which patterns need what they match ignoring case.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Icase {
    /// Only those that match nothing as written (the refusal).
    Unmatched,
    /// All of them (the warnings).
    All,
}

/// What a pattern came to.
#[derive(Clone)]
pub(super) enum Entry {
    Matched(Matched),
    /// Not a valid glob: listing it says why.
    Invalid,
    /// Valid, but too big for globset to match even on its own (its regex size limit). It
    /// can't be checked, so it's an error: never "matches nothing", which would refuse nothing.
    TooBig,
}

impl Entry {
    pub(super) fn matched(&self) -> Option<&Matched> {
        match self {
            Self::Matched(matched) => Some(matched),
            Self::Invalid | Self::TooBig => None,
        }
    }
}

/// What one pass found for a pattern.
enum Outcome {
    Files(BTreeSet<String>),
    Invalid,
    TooBig,
}

/// Each pattern's result.
#[derive(Default)]
pub(super) struct Cache(Mutex<BTreeMap<String, Entry>>);

impl Cache {
    /// What each of `patterns` matches among `files` and `links`, computing only what isn't
    /// known yet.
    pub(super) fn matched(
        &self,
        files: &[String],
        links: &[String],
        patterns: &[&str],
        icase: Icase,
    ) -> Vec<Entry> {
        let mut cache = self.0.lock().expect("the case cache lock");
        let new: Vec<&str> = unique(patterns.iter().copied().filter(|p| !cache.contains_key(*p)));
        for (pattern, outcome) in pass(files, links, &new, false) {
            let entry = match outcome {
                Outcome::Files(exact) => Entry::Matched(Matched {
                    exact: Arc::new(exact),
                    icase: None,
                }),
                Outcome::Invalid => Entry::Invalid,
                Outcome::TooBig => Entry::TooBig,
            };
            cache.insert(pattern.to_string(), entry);
        }
        let wanted: Vec<&str> = unique(patterns.iter().copied().filter(|pattern| {
            matches!(&cache[*pattern], Entry::Matched(matched)
                if matched.icase.is_none() && (icase == Icase::All || matched.exact.is_empty()))
        }));
        for (pattern, outcome) in pass(files, links, &wanted, true) {
            let Some(entry) = cache.get_mut(pattern) else {
                continue;
            };
            match (entry, outcome) {
                (Entry::Matched(matched), Outcome::Files(found)) => {
                    matched.icase = Some(Arc::new(found));
                }
                (entry, Outcome::TooBig) => *entry = Entry::TooBig,
                _ => {}
            }
        }
        patterns
            .iter()
            .map(|pattern| cache[*pattern].clone())
            .collect()
    }
}

fn unique<'a>(patterns: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut seen = BTreeSet::new();
    patterns.filter(|pattern| seen.insert(*pattern)).collect()
}

/// One pass over the files for every pattern: what each matches. A submodule counts as a file, by its path, when the pattern could match a path
/// inside it.
fn pass<'a>(
    files: &[String],
    links: &[String],
    patterns: &[&'a str],
    icase: bool,
) -> Vec<(&'a str, Outcome)> {
    if patterns.is_empty() {
        return Vec::new();
    }
    let mut builder = GlobSetBuilder::new();
    // Each glob's pattern, by its position in the set.
    let mut owner = Vec::new();
    let mut valid = Vec::new();
    for (index, pattern) in patterns.iter().enumerate() {
        let Ok(pair) = globs(pattern) else {
            valid.push(None);
            continue;
        };
        let Ok(alternatives) = expanded(&pair) else {
            valid.push(None);
            continue;
        };
        let built: Option<Vec<_>> = alternatives
            .iter()
            .map(|glob| {
                GlobBuilder::new(glob)
                    .literal_separator(true)
                    .backslash_escape(true)
                    .case_insensitive(icase)
                    .build()
                    .ok()
            })
            .collect();
        let Some(built) = built else {
            valid.push(None);
            continue;
        };
        for glob in built {
            builder.add(glob);
            owner.push(index);
        }
        valid.push(Some(pair));
    }
    let Ok(set) = builder.build() else {
        // Too big for one set (globset's regex size limit): match each half on its own, down
        // to one pattern, which is then too big alone. Never "matches nothing": a refusal
        // missed here is a false skip.
        if patterns.len() == 1 {
            return vec![(patterns[0], Outcome::TooBig)];
        }
        let (left, right) = patterns.split_at(patterns.len() / 2);
        let mut halves = pass(files, links, left, icase);
        halves.extend(pass(files, links, right, icase));
        return halves;
    };
    let mut found: Vec<BTreeSet<String>> = vec![BTreeSet::new(); patterns.len()];
    let mut hits = Vec::new();
    for file in files {
        set.matches_into(file, &mut hits);
        for &hit in &hits {
            found[owner[hit]].insert(file.clone());
        }
    }
    for (index, pair) in valid.iter().enumerate() {
        let Some(pair) = pair else { continue };
        for link in links {
            let reaches = if icase {
                gitlinks::reaches_inside_ignoring_case(pair, link)
            } else {
                gitlinks::reaches_inside(pair, link)
            };
            if reaches {
                found[index].insert(link.clone());
            }
        }
    }
    patterns
        .iter()
        .zip(found)
        .zip(&valid)
        .map(|((pattern, set), pair)| {
            let outcome = match pair {
                Some(_) => Outcome::Files(set),
                None => Outcome::Invalid,
            };
            (*pattern, outcome)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::pass;

    /// Globs heavy enough that 1,000 of them don't fit in one glob set.
    fn heavy(count: usize) -> Vec<String> {
        (0..count)
            .map(|i| {
                format!("p{i}/**/{{alpha,beta,gamma,delta,epsilon,zeta}}*[!x]*/**/[a-z][a-z]?[0-9]*.{{rs,toml,md,yml,json}}")
            })
            .collect()
    }

    /// When the combined set won't build, each pattern is still matched: a pattern that
    /// matched nothing would never be refused, and the job would skip a change to the file.
    #[test]
    fn a_set_too_big_to_build_still_matches_every_pattern() {
        let heavy = heavy(1000);
        // Built as `pass` builds it: each pattern's two globs, case ignored.
        let mut builder = globset::GlobSetBuilder::new();
        for pattern in &heavy {
            for glob in super::globs(pattern).unwrap() {
                builder.add(
                    globset::GlobBuilder::new(&glob)
                        .literal_separator(true)
                        .backslash_escape(true)
                        .case_insensitive(true)
                        .build()
                        .unwrap(),
                );
            }
        }
        assert!(builder.build().is_err(), "the set must be too big to build");
        let mut patterns = vec!["DOCS/guide.md"];
        patterns.extend(heavy.iter().map(String::as_str));
        let files = [
            "docs/guide.md".to_string(),
            "p7/a/alpha1/b/ab12.rs".to_string(),
        ];
        for (icase, wanted) in [(true, "docs/guide.md"), (false, "p7/a/alpha1/b/ab12.rs")] {
            let found = pass(&files, &[], &patterns, icase);
            assert_eq!(found.len(), patterns.len());
            let index = if icase { 0 } else { 8 };
            let super::Outcome::Files(matched) = &found[index].1 else {
                panic!("pattern {index} wasn't matched");
            };
            assert!(matched.contains(wanted), "{icase}: {matched:?}");
        }
    }

    /// One glob too big for globset even alone (12,000 heavy parts in a row; braces stand for
    /// at most 1024 patterns, so not an alternation).
    fn huge() -> String {
        let parts: Vec<String> = (0..12000)
            .map(|i| format!("alpha{i}*[!x]*[a-z]?[0-9]*"))
            .collect();
        format!("p/**/{}/**", parts.join(""))
    }

    /// Halving ends at one pattern: one that still won't build is reported as too big, never
    /// as matching nothing.
    #[test]
    fn a_pattern_too_big_alone_is_reported() {
        let huge = huge();
        assert!(
            globset::GlobBuilder::new(&huge).build().is_ok(),
            "the glob itself must parse"
        );
        let files = ["docs/guide.md".to_string()];
        let patterns = ["DOCS/guide.md", huge.as_str()];
        for icase in [false, true] {
            let found = pass(&files, &[], &patterns, icase);
            assert!(matches!(found[1].1, super::Outcome::TooBig), "{icase}");
            assert!(matches!(found[0].1, super::Outcome::Files(_)), "{icase}");
        }
    }
}
