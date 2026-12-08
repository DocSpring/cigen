//! A job that runs GitHub's own matrix (`github: { strategy }`), planned as one unit: the planner
//! looks up one pass for the whole matrix, under the job's hash without an entry, and the gate
//! records it only when the job succeeded, which needs every entry to have succeeded. That hash
//! covers the `strategy` block as written (the job's config is hashed whole) and the hashes of
//! the jobs it needs. Each entry still
//! checks its own pass in the job, so when the plan runs the job, an entry that passed before
//! skips its steps.
//!
//! The unit hash covers the `strategy` block as written, `fail-fast` and `max-parallel` too:
//! they change which entries run at once, not what an entry does, but hashing the block whole
//! means no part of it can be left out by mistake, and changing one reruns the job once.
//!
//! The planner leaves a matrix job out when that unit pass could say more than the entries did:
//! - A `strategy` with an expression (`${{ fromJSON(needs.gen.outputs.matrix) }}`, a value
//!   from `vars`): its entries aren't known when the planner hashes, and the hash covers the
//!   expression's text, never its value. A generator that read something other than files could
//!   hand the job new entries under the same hash.
//! - `continue-on-error`: the job succeeds with an entry that failed (probe run
//!   https://github.com/cigen-dev/matrix-skip-probe/actions/runs/47868417683), so its success
//!   doesn't mean every entry passed.
//! - A runner, container, image or service that reads the matrix: the job's hash covers its
//!   runner and images, and without an entry the planner can't resolve them as each entry does.

use crate::plugin::protocol::JobDefinition;

/// Whether `job` runs GitHub's own matrix.
pub fn runs_github_matrix(job: &JobDefinition) -> bool {
    job.extra.contains_key("strategy")
}

/// The reason given for a matrix job whose `strategy` has an expression.
pub const MATRIX_EXPRESSION: &str =
    "it runs GitHub's own matrix from an expression, whose entries the planner can't know or hash";

/// The reason given for a matrix job with `continue-on-error`.
pub const MATRIX_CONTINUE_ON_ERROR: &str = "it runs GitHub's own matrix with `continue-on-error`, so the job succeeds even when an entry failed";

/// The reason given for a matrix job whose runner or images read the matrix.
pub const MATRIX_RUNNER: &str = "it runs GitHub's own matrix, and its runner, container, image or services read `matrix`, which the planner can't resolve without an entry";

/// Why the planner leaves out matrix job `job`, or `None` if it plans it as one unit.
pub fn matrix_reason(job: &JobDefinition) -> Option<&'static str> {
    if job
        .extra
        .get("strategy")
        .is_some_and(|strategy| strategy.contains("${{"))
    {
        return Some(MATRIX_EXPRESSION);
    }
    if job.extra.contains_key("continue-on-error") {
        return Some(MATRIX_CONTINUE_ON_ERROR);
    }
    let reads = |text: &str| text.to_ascii_lowercase().contains("matrix");
    let runner = ["runs-on", "container", "services"]
        .iter()
        .filter_map(|key| job.extra.get(*key))
        .any(|value| reads(value));
    if runner || reads(&job.image) || reads(&job.runner) || job.services.iter().any(|s| reads(s)) {
        return Some(MATRIX_RUNNER);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(extra: &[(&str, &str)]) -> JobDefinition {
        JobDefinition {
            id: "tests".into(),
            extra: [("strategy", "matrix:\n  shard: [a, b]")]
                .iter()
                .chain(extra)
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn a_plain_matrix_is_planned() {
        assert_eq!(matrix_reason(&job(&[("runs-on", "ubuntu-latest")])), None);
    }

    #[test]
    fn a_matrix_from_an_expression_is_left_out() {
        for strategy in [
            "matrix: ${{ fromJSON(needs.gen.outputs.matrix) }}",
            "matrix:\n  shard: ${{ fromJSON(vars.SHARDS) }}",
            "fail-fast: ${{ github.event_name == 'push' }}\nmatrix:\n  shard: [a, b]",
        ] {
            let mut job = job(&[]);
            job.extra.insert("strategy".into(), strategy.into());
            assert_eq!(matrix_reason(&job), Some(MATRIX_EXPRESSION), "{strategy}");
        }
    }

    #[test]
    fn continue_on_error_leaves_it_out() {
        let reason = matrix_reason(&job(&[("continue-on-error", "${{ matrix.experimental }}")]));
        assert_eq!(reason, Some(MATRIX_CONTINUE_ON_ERROR));
        let reason = matrix_reason(&job(&[("continue-on-error", "true")]));
        assert_eq!(reason, Some(MATRIX_CONTINUE_ON_ERROR));
    }

    #[test]
    fn a_runner_or_image_from_the_matrix_leaves_it_out() {
        for (key, value) in [
            ("runs-on", "${{ matrix.os }}"),
            ("container", "node:${{ matrix.node }}"),
            ("services", "db:\n  image: postgres:${{ matrix.pg }}"),
        ] {
            assert_eq!(
                matrix_reason(&job(&[(key, value)])),
                Some(MATRIX_RUNNER),
                "{key}"
            );
        }
        let image = JobDefinition {
            image: "ruby:${{ matrix.ruby }}".into(),
            ..job(&[])
        };
        assert_eq!(matrix_reason(&image), Some(MATRIX_RUNNER));
    }
}
