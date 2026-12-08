//! The inputs a job's hash derives from its modules and steps (`inputs::derive`), as hashing
//! takes them: a file planning needs that git can't give, or a checkout that isn't the run's
//! commit, makes the hash a value used once.

use crate::hashing::floating::{FloatingPin, ImageContext, with_image_context};
use crate::inputs;
use crate::schema::CigenConfig;
use anyhow::Result;
use std::path::Path;

pub(super) fn derived(
    config: &CigenConfig,
    job_id: &str,
    base_dir: &Path,
    context: ImageContext,
) -> Result<inputs::Derived> {
    let derived = with_image_context(context, || inputs::derive(config, job_id, base_dir));
    // A file planning needs that git can't give (a blob a partial clone couldn't fetch, a link
    // loop) makes the hash a value used once: the job runs, never skips on a guess.
    let mut derived = match derived {
        Err(error) if crate::tree::is_unreadable(&error) => {
            let mut derived = inputs::Derived::default();
            derived
                .floating
                .push(FloatingPin::unhashable(format!("{error:#}")));
            derived
        }
        derived => derived?,
    };
    // On GitHub Actions, a tree that isn't `$GITHUB_SHA`'s makes the hash a value used once.
    if let Some(problem) = crate::checkout_guard::problem(base_dir) {
        derived.floating.push(FloatingPin::unhashable(problem));
    }
    Ok(derived)
}
