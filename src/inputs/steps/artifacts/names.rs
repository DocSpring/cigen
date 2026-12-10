//! An artifact's name as the literal names it may take (#579): each `${{ matrix.<key> }}`
//! expanded from a matrix whose values cigen knows, and an expression that's the same in every
//! job of a run (`${{ github.sha }}`) left as text. Any other expression (`env`, `inputs`,
//! `strategy`, a matrix value cigen doesn't know) may differ between jobs, so the name is unknown.

use crate::schema::Job;
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};

/// Expressions with one value for the whole run, put in one spelling.
static RUN_WIDE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"\$\{\{\s*(github\.(?:sha|run_id|run_number|run_attempt))\s*\}\}")
        .expect("a valid regex")
});

/// The values each key of `job`'s GitHub matrix takes, when every one is in some combination:
/// a literal list per key, with no `exclude` (which may drop every combination with a value)
/// and no cigen `matrix:`. An `include` entry's value is in the combination it makes or joins.
/// `None` otherwise; an empty map for a job with no matrix.
pub(super) fn literal_matrix(job: &Job) -> Option<BTreeMap<String, BTreeSet<String>>> {
    if job.matrix.is_some() {
        return None;
    }
    let github = job.github.as_ref();
    let matrix = github
        .and_then(|block| block.get("strategy"))
        .and_then(|strategy| strategy.get("matrix"));
    let Some(matrix) = matrix else {
        return Some(BTreeMap::new());
    };
    let matrix = matrix.as_mapping()?;
    if matrix.contains_key("exclude") {
        return None;
    }
    // A key whose values cigen can't read is left out, so a name using it doesn't expand.
    Some(super::super::matrix::values(github))
}

/// The literal names `name` takes with `matrix`'s values (`None`: no matrix is known), each run-
/// wide expression in one spelling. `None` when it holds any other expression, or a matrix key
/// without known values.
pub(super) fn expanded(
    name: &str,
    matrix: Option<&BTreeMap<String, BTreeSet<String>>>,
) -> Option<Vec<String>> {
    let name = RUN_WIDE.replace_all(name.trim(), "$${{ $1 }}").into_owned();
    let names = if name.contains("matrix.") {
        super::super::matrix::instances(&name, matrix?)?
    } else {
        vec![name]
    };
    let literal = names
        .iter()
        .all(|name| !RUN_WIDE.replace_all(name, "").contains("${{"));
    literal.then_some(names)
}

#[cfg(test)]
mod tests {
    use super::expanded;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn a_name_expands_only_from_known_values() {
        let matrix: BTreeMap<String, BTreeSet<String>> =
            [("os".to_string(), ["linux", "mac"].map(String::from).into())].into();
        let names = |name: &str| expanded(name, Some(&matrix));
        assert_eq!(names("dist"), Some(vec!["dist".into()]));
        assert_eq!(
            names("build-${{ matrix.os }}"),
            Some(vec!["build-linux".into(), "build-mac".into()])
        );
        assert_eq!(
            names("app-${{github.sha}}"),
            Some(vec!["app-${{ github.sha }}".into()])
        );
        assert_eq!(names("build-${{ matrix.arch }}"), None);
        assert_eq!(names("build-${{ env.OS }}"), None);
        assert_eq!(names("build-${{ inputs.os }}"), None);
        assert_eq!(expanded("build-${{ matrix.os }}", None), None);
    }
}
