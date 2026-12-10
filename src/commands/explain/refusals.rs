//! What cigen refused in a job's steps and keys, as `cigen explain` lists it: each trusted
//! (`trust_inputs`) or set-aside (`strict_inputs: false`) step with what it overrides, and each
//! refusal that makes the job run every time.

use cigen::inputs::trust::{Handling, Refusal};

/// Each refused step or key, by what became of it.
pub(super) fn push(out: &mut String, refusals: &[Refusal]) {
    for (handling, title) in [
        (
            Handling::Trusted,
            "Trusted steps (`trust_inputs`: the reason and the step are hashed; what cigen refused is a note.\n  \
             cigen doesn't follow a trusted step's directory changes, writes outside the project (settings, an\n  \
             environment file), unnamed writes, links out of the project, git hooks, or the scripts, local\n  \
             actions and build contexts it can't name: declare in `inputs` what the step reads)",
        ),
        (
            Handling::SetAside,
            "Steps set aside (`strict_inputs: false`: what cigen refused is a note)",
        ),
        (
            Handling::Refused,
            "Refused (`strict_inputs` with no `trust_inputs`: the job runs every time)",
        ),
    ] {
        let mine: Vec<&Refusal> = (refusals.iter())
            .filter(|refusal| refusal.handling == handling)
            .collect();
        if mine.is_empty() {
            continue;
        }
        out.push_str(&format!("\n{title}:\n"));
        let mut last = None;
        for refusal in mine {
            if last != Some(&refusal.origin) {
                match &refusal.origin.trusted {
                    Some(reason) => {
                        out.push_str(&format!("  {}: {reason:?}\n", refusal.origin.label))
                    }
                    None => out.push_str(&format!("  {}\n", refusal.origin.label)),
                }
                last = Some(&refusal.origin);
            }
            out.push_str(&format!("    refused: {}\n", refusal.why));
        }
    }
}
