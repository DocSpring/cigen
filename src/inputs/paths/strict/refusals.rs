//! Which of the grammar's reasons an entry `strict_moves` gave holds, for the advice and notes
//! built from it.

use super::why::Why;

/// The grammar's reason that starts an entry `strict_moves` gave (`<reason> (`<line>`)`), if
/// any: the longest, as one reason's text can start another's.
fn refused(entry: &str) -> Option<Why> {
    Why::ALL
        .iter()
        .filter(|why| entry.starts_with(&format!("{} (`", why.text())))
        .max_by_key(|why| why.text().len())
        .copied()
}

/// The hint for an entry `strict_moves` gave, when a reason of the grammar's starts it.
pub(crate) fn refusal_hint(entry: &str) -> Option<&'static str> {
    refused(entry).map(Why::hint)
}

/// Whether an entry `strict_moves` gave is a write outside the project whose result can change
/// (#564): what it leaves, not which scripts it runs, is what cigen can't tell.
pub(crate) fn leaves_outside(entry: &str) -> bool {
    let outside = [
        Why::DownloadOutside,
        Why::EditOutside,
        Why::UnseenTarget,
        Why::UnseenContent,
    ];
    refused(entry).is_some_and(|why| outside.contains(&why))
}

/// Whether an entry `strict_moves` gave is a step after a vouched one, whose hint says to vouch.
pub(crate) fn after_vouched(entry: &str) -> bool {
    let after = [
        Why::AfterVouched,
        Why::AfterVouchedWrite,
        Why::AfterVouchedEnv,
    ];
    refused(entry).is_some_and(|why| after.contains(&why))
}

/// Whether an entry `strict_moves` gave is a step refused only because a vouched step before it
/// may have written project files ([`Why::AfterVouchedWrite`]).
pub(in crate::inputs) fn after_vouched_write(entry: &str) -> bool {
    refused(entry) == Some(Why::AfterVouchedWrite)
}
