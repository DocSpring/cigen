//! A part can have a step the matrix as written never showed cigen: on Windows, a `run:` with no
//! `shell` is a PowerShell script, and strict inputs refuse one of more than one command. A
//! split must never turn a config that generated into one that doesn't, so such a job stays
//! whole.

use crate::inputs::trust::Handling;
use crate::schema::{CigenConfig, Job, Unsplit};
use std::collections::BTreeMap;
use std::path::Path;

/// Puts back `whole` (each split job as written, from [`super::split`]) for a split job whose
/// parts have a step or key strict inputs refuse, or whose steps can't be read, and notes why.
/// It runs whenever a config loads, so the generated workflow and each job's own hash see the
/// same jobs.
pub fn keep_whole_where_refused(
    config: &mut CigenConfig,
    whole: BTreeMap<String, Job>,
    root: &Path,
) {
    for (id, job) in whole {
        let refused = match crate::inputs::refusals(config, &id, Some(root)) {
            Ok((refusals, _)) => refusals
                .into_iter()
                .find(|refusal| refusal.handling == Handling::Refused)
                .map(|refusal| refusal.why),
            Err(error) => Some(format!("{error:#}")),
        };
        if let Some(why) = refused {
            config.jobs.insert(id.clone(), job);
            config.unsplit_matrices.insert(
                id,
                Unsplit {
                    reason: format!("a part of it has a step cigen can't read ({why})"),
                    fix: Some(
                        "Make the step one cigen can read (on Windows, `shell: bash` for a script of more than one command), or give it `trust_inputs` if what it reads needn't skip the job; then cigen splits the matrix.".to_string(),
                    ),
                },
            );
        }
    }
}
