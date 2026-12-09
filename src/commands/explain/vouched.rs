//! The steps a job vouches for, as `cigen explain` lists them.

use cigen::inputs::Vouched;

/// Each vouched step, its reason and what cigen refused in it.
pub(super) fn push(out: &mut String, vouched: &[Vouched]) {
    if vouched.is_empty() {
        return;
    }
    out.push_str(
        "\nVouched steps (the reason and the step are hashed; what cigen refused is a note):\n",
    );
    for entry in vouched {
        out.push_str(&format!("  {}: {:?}\n", entry.step, entry.reason));
        if entry.refused.is_empty() && entry.kept.is_empty() {
            out.push_str("    nothing refused: cigen reads all of it\n");
        }
        for refused in &entry.refused {
            out.push_str(&format!("    refused, now a note: {refused}\n"));
        }
        for kept in &entry.kept {
            out.push_str(&format!("    refused, still a reason to run: {kept}\n"));
        }
        for step in &entry.later {
            let after = cigen::inputs::vouched::after(step, &entry.step);
            out.push_str(&format!("    makes a later step always run: {after}\n"));
        }
    }
}
