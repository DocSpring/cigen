//! What cigen refused in a job's steps and keys, as `cigen explain` lists it: each trusted
//! (`trust_inputs`) or set-aside (`strict_inputs: false`) step with what it overrides, and each
//! refusal that makes the job run every time.

use cigen::inputs::trust::{Handling, Refusal};

/// Each refused step or key, by what became of it.
pub(super) fn push(out: &mut String, refusals: &[Refusal]) {
    for (handling, title) in [
        (
            Handling::Trusted,
            "Trusted steps (`trust_inputs`: the reason and the step are hashed; what cigen refused is a note)",
        ),
        (
            Handling::SetAside,
            "Steps set aside (`strict_inputs: false`: what cigen refused is a note)",
        ),
        (
            Handling::Unseen,
            "Runs what cigen never saw, or leaves outside the project what can differ (even with `strict_inputs: false`, the job runs every time)",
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
        if handling == Handling::Trusted {
            out.push_str(&format!("  {}\n", cigen::inputs::trust::report::UNFOLLOWED));
        }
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
