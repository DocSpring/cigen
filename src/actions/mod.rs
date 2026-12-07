//! The actions cigen writes into generated GitHub workflows, each pinned to a full commit SHA.
//! The pins live in `action.yml` beside this file, a composite action Dependabot keeps current;
//! `build.rs` turns it into the constants below (`CHECKOUT`, `CHECKOUT_TAG`, ...), so a bump
//! needs no code change. A user's own `uses:` is never rewritten.

include!(concat!(env!("OUT_DIR"), "/action_pins.rs"));

/// The release tag of a `uses` cigen pinned (`v7.0.1` for the checkout pin), for the comment
/// beside it in generated output; `None` for any other `uses`.
pub fn tag_of(uses: &str) -> Option<&'static str> {
    ALL.iter()
        .find(|(_, pinned, _)| *pinned == uses)
        .map(|(_, _, tag)| *tag)
}

/// One pin: its role, its `uses` and its release tag.
pub type Pin = (&'static str, &'static str, &'static str);

thread_local! {
    static TABLE: std::cell::Cell<&'static [Pin]> = const { std::cell::Cell::new(ALL) };
}

/// The table the hasher reads: [`ALL`], or a test's bumped copy ([`with_table`]).
pub fn table() -> &'static [Pin] {
    TABLE.with(std::cell::Cell::get)
}

/// Runs `f` with `table` in place of [`ALL`] on this thread, as a pin bump would leave it.
#[cfg(test)]
pub(crate) fn with_table<T>(table: &'static [Pin], f: impl FnOnce() -> T) -> T {
    let previous = TABLE.with(|current| current.replace(table));
    let result = f();
    TABLE.with(|current| current.set(previous));
    result
}

/// The pins of `table` a job's generated steps use: the checkout, for a config that generates
/// GitHub workflows, and each pin whose action a module's expansion names (`module_entries`, the
/// canonical JSON of each module's entry in the job's hash). They go into the job's hash, so
/// between two builds of one cigen version a pin bump reruns only the jobs that use it (a
/// cigen release reruns every job anyway: each hash covers cigen's version). The skip cache and the `cigen-bin` download are left
/// out: they decide whether the job's steps run, never what they do.
pub fn used_by(table: &[Pin], github: bool, module_entries: &[&str]) -> Vec<Pin> {
    table
        .iter()
        .filter(|(role, uses, _)| {
            let name = uses.split('@').next().unwrap_or(uses);
            (github && *role == "checkout")
                || module_entries
                    .iter()
                    .any(|entry| entry.contains(&format!("\"{name}@")))
        })
        .copied()
        .collect()
}

#[cfg(test)]
mod tests;
