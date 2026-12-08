//! A workflow job's `filters: { tags }` and what it does in a tag pipeline. CircleCI runs no job
//! for a tag unless the job's filters name tags, and then only a tag `only` takes and `ignore`
//! doesn't; a filter with neither takes no tag. A pattern in slashes (`/^v.*/`) is a regular
//! expression that must match the whole tag; any other pattern is the tag itself. In a branch
//! pipeline the tag filter changes nothing.

use anyhow::{Context, Result};

/// A job's `filters.tags`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TagFilter {
    pub only: Vec<String>,
    pub ignore: Vec<String>,
}

impl TagFilter {
    /// Whether a pipeline for `tag` runs the job.
    pub fn takes(&self, tag: &str) -> Result<bool> {
        let any = |patterns: &[String]| -> Result<bool> {
            for pattern in patterns {
                if matches(pattern, tag)? {
                    return Ok(true);
                }
            }
            Ok(false)
        };
        if self.only.is_empty() && self.ignore.is_empty() {
            return Ok(false);
        }
        let only = self.only.is_empty() || any(&self.only)?;
        Ok(only && !any(&self.ignore)?)
    }
}

fn matches(pattern: &str, tag: &str) -> Result<bool> {
    match pattern
        .strip_prefix('/')
        .and_then(|rest| rest.strip_suffix('/'))
    {
        Some(regex) => {
            let whole = regex::Regex::new(&format!("^(?:{regex})$"))
                .with_context(|| format!("tag filter `{pattern}` isn't a regular expression"))?;
            Ok(whole.is_match(tag))
        }
        None => Ok(pattern == tag),
    }
}

#[cfg(test)]
mod tests {
    use super::TagFilter;

    fn filter(only: &[&str], ignore: &[&str]) -> TagFilter {
        TagFilter {
            only: only.iter().map(|p| p.to_string()).collect(),
            ignore: ignore.iter().map(|p| p.to_string()).collect(),
        }
    }

    #[test]
    fn a_regular_expression_must_match_the_whole_tag() {
        let all = filter(&["/.*/"], &[]);
        assert!(all.takes("v1.2.3+build/x").unwrap());
        let v = filter(&["/v[0-9]+/"], &[]);
        assert!(v.takes("v12").unwrap());
        assert!(!v.takes("v12-rc").unwrap());
        assert!(!v.takes("xv12").unwrap());
    }

    #[test]
    fn a_plain_pattern_is_the_tag_itself_and_ignore_comes_after_only() {
        assert!(filter(&["v1"], &[]).takes("v1").unwrap());
        assert!(!filter(&["v1"], &[]).takes("v10").unwrap());
        assert!(!filter(&["/v.*/"], &["/v0.*/"]).takes("v0.1").unwrap());
        assert!(filter(&[], &["/v0.*/"]).takes("v1").unwrap());
        // Neither `only` nor `ignore` takes no tag.
        assert!(!filter(&[], &[]).takes("v1").unwrap());
    }
}
