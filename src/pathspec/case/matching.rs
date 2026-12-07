//! What many patterns match over one listing, in as few passes as there can be: one combined
//! glob set per pass (exact, then ignoring case), each pattern's result kept, so a pattern
//! several jobs share is matched once. The case-ignoring pass runs only for the patterns that
//! need it.

use super::super::{gitlinks, globs};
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

/// Each pattern's result: `None` for one that isn't a valid glob (listing it says why).
#[derive(Default)]
pub(super) struct Cache(Mutex<BTreeMap<String, Option<Matched>>>);

impl Cache {
    /// What each of `patterns` matches among `files` and `links`, computing only what isn't
    /// known yet.
    pub(super) fn matched(
        &self,
        files: &[String],
        links: &[String],
        patterns: &[&str],
        icase: Icase,
    ) -> Vec<Option<Matched>> {
        let mut cache = self.0.lock().expect("the case cache lock");
        let new: Vec<&str> = unique(patterns.iter().copied().filter(|p| !cache.contains_key(*p)));
        for (pattern, exact) in pass(files, links, &new, false) {
            cache.insert(
                pattern.to_string(),
                exact.map(|exact| Matched {
                    exact: Arc::new(exact),
                    icase: None,
                }),
            );
        }
        let wanted: Vec<&str> = unique(patterns.iter().copied().filter(|pattern| {
            cache[*pattern].as_ref().is_some_and(|matched| {
                matched.icase.is_none() && (icase == Icase::All || matched.exact.is_empty())
            })
        }));
        for (pattern, found) in pass(files, links, &wanted, true) {
            if let (Some(Some(matched)), Some(found)) = (cache.get_mut(pattern), found) {
                matched.icase = Some(Arc::new(found));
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

/// One pass over the files for every pattern: what each matches (`None` when it isn't a
/// valid glob). A submodule counts as a file, by its path, when the pattern could match a path
/// inside it.
fn pass<'a>(
    files: &[String],
    links: &[String],
    patterns: &[&'a str],
    icase: bool,
) -> Vec<(&'a str, Option<BTreeSet<String>>)> {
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
        let built: Option<Vec<_>> = pair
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
        // Each glob built alone, so the set does too; if it ever didn't, no pattern counts as
        // valid and listing each says why.
        return patterns.iter().map(|pattern| (*pattern, None)).collect();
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
        .map(|((pattern, set), pair)| (*pattern, pair.as_ref().map(|_| set)))
        .collect()
}
