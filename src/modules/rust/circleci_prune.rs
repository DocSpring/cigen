//! What the rust module's CircleCI cache holds, as the Cargo book and Swatinem/rust-cache (the
//! GitHub path) advise: from `~/.cargo`, only the registry index, the downloaded `.crate` files
//! and git's databases (the book's "Caching the Cargo home in CI"; `registry/src` and
//! `git/checkouts` are rebuilt from them), and a `target/` without the workspace crates or the
//! incremental state, so it holds the dependencies' builds alone and stops growing.
//!
//! A restored cache must never change what a build does. Cargo's fingerprints name the rustc
//! and the features, and a workspace crate's build counts as fresh only while its sources are
//! older than it, which a fresh checkout's are not. Pruning the workspace crates before the save
//! takes the file times out of that question.
use crate::modules::in_path;
use crate::modules::steps::run;
use crate::schema::Step;

/// The paths the save holds.
pub(super) fn paths(path: &str) -> Vec<String> {
    vec![
        "~/.cargo/registry/index".to_string(),
        "~/.cargo/registry/cache".to_string(),
        "~/.cargo/git/db".to_string(),
        in_path(path, "target"),
    ]
}

/// Turns incremental compilation off for the job's steps unless the job sets it, as
/// rust-cache does: its state is never saved, so it costs time and saves none.
pub(super) fn incremental_step() -> Step {
    run(
        "Turn off incremental compilation",
        "[ -n \"${CARGO_INCREMENTAL+set}\" ] || echo 'export CARGO_INCREMENTAL=0' >> \"$BASH_ENV\"\n",
    )
}

/// The script that prunes `target/` before the save, run from the crate's folder. `cargo clean
/// --workspace` arrived in Cargo 1.93 (the Cargo Book's changelog,
/// <https://doc.rust-lang.org/cargo/CHANGELOG.html#cargo-193-2026-01-22>), so an older Cargo cleans
/// each member with `-p`. A failure
/// leaves the cache as cargo left it and never fails the job.
pub(super) const PRUNE: &str = r#"if [ -d target ]; then
  # Cargo 1.93 and later clean the workspace members in one go; older ones, one by one.
  cargo clean --offline --workspace 2>/dev/null ||
    cargo tree --offline --workspace --depth 0 --prefix none --format '{p}' |
    while read -r name version _; do
      [ -z "$name" ] || cargo clean --offline -p "$name@${version#v}" || true
    done || true
  find target -type d -name incremental -prune -exec rm -rf {} + || true
fi
"#;

/// The step that prunes `target/` before the save.
pub(super) fn prune_step(path: &str) -> Step {
    let script = if path == "." {
        PRUNE.to_string()
    } else {
        format!("cd {path}\n{PRUNE}")
    };
    run("Prune cargo cache", script)
}
