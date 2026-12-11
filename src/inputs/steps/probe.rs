//! Whether a step needed what trusted steps before it left (a write cigen can't name, an
//! environment file, git hooks): it's read again as if they had left it, and each refusal for
//! an earlier step's leftovers covers those steps' trust (`origins`). The walk itself reads the
//! step without them, so nothing here refuses the step.

use crate::inputs::paths::{Carried, Left, Move, Rules, after_earlier_step, strict_moves_after};

/// The refusals of `text` that come from what `left` would leave, read from `carried`.
pub(super) fn refusals(
    text: &str,
    windows: bool,
    rules: &Rules,
    carried: &Carried,
    left: &Left,
) -> Vec<String> {
    let mut probe = carried.clone();
    if left.unnamed && !probe.unnamed {
        probe.unnamed = true;
        probe.unnamed_line = left.unnamed_line.clone();
    }
    probe.env_file |= left.env_file;
    probe.hooks |= left.hooks;
    (strict_moves_after(text, windows, rules, &mut probe).into_iter())
        .filter_map(|step| match step {
            Move::Unreadable(why) if after_earlier_step(&why).is_some() => Some(why),
            _ => None,
        })
        .collect()
}
