//! Evaluates the `.star` files of a cigen config, for cigen (cigen#648).
//!
//! A separate binary, so its dependencies stay out of cigen's build (`Cargo.toml`). It has no
//! filesystem, clock, environment or network: the `.star` files, `repo.*` and `yaml.decode` all
//! go to cigen over the pipe ([`protocol`]), which reads the files git tracks with the tree reader
//! hashing uses. `.clippy.toml` refuses the calls that would read anything directly.

mod builtins;
mod convert;
mod error;
mod eval;
mod host;
mod loader;
pub mod memory;
pub mod protocol;

pub use eval::exit_with;
pub use host::Host;

/// The stack evaluation runs on. The tick budget allows nesting a value about a million levels
/// deep, and starlark's `str()`, `repr` and freezing recurse once per level, so this is room for
/// that at the deepest (tests/starlark_config.rs). Only the pages a deep value touches are used.
pub const STACK: usize = 1 << 30;
use loader::Loader;
use protocol::{In, Out, PROTOCOL};

/// Says hello, evaluates the entries cigen names, and answers `done` or `failed`.
pub fn serve(host: Host) -> anyhow::Result<()> {
    host.send(&Out::Hello {
        protocol: PROTOCOL,
        version: env!("CARGO_PKG_VERSION"),
    })?;
    let In::Evaluate { entries } = host.receive()? else {
        anyhow::bail!("cigen's first message wasn't `evaluate`");
    };
    let loader = Loader::new(host);
    match eval::evaluate(&loader, &entries) {
        Ok((registrations, ticks)) => loader.host().send(&Out::Done {
            registrations: &registrations,
            ticks,
        }),
        Err(failure) => loader.host().send(&Out::Failed(&failure)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::io::Write;
    use std::rc::Rc;

    #[derive(Clone, Default)]
    struct Shared(Rc<RefCell<Vec<u8>>>);

    impl Write for Shared {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.borrow_mut().write(bytes)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Serves `answers` (cigen's lines, `evaluate` first) and returns the evaluator's lines.
    fn serve_lines(answers: &[serde_json::Value]) -> Vec<serde_json::Value> {
        let input: String = answers.iter().map(|line| format!("{line}\n")).collect();
        let output = Shared::default();
        let host = Host::new(
            Box::new(std::io::Cursor::new(input)),
            Box::new(output.clone()),
        );
        serve(host).unwrap();
        let text = String::from_utf8(output.0.borrow().clone()).unwrap();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// The names a `.star` file sees: Starlark's standard library with `json` and `print`, and
    /// cigen's three namespaces. None of them reads a file, the clock or the environment; a
    /// starlark upgrade that adds a global shows up here.
    #[test]
    fn the_globals_are_the_standard_library_and_cigens_namespaces() {
        let globals = builtins::globals();
        let mut names: Vec<String> = globals
            .names()
            .map(|name| name.as_str().to_string())
            .collect();
        names.sort();
        assert_eq!(
            names.join(" "),
            "False None True abs all any bool bytes chr cigen dict dir enumerate fail float \
             getattr hasattr hash int json len list max min ord print range repo repr reversed \
             sorted str tuple type yaml zip"
        );
    }

    /// The budget and the heap limit leave ten times the room a large config takes: a thousand
    /// jobs, each built by a helper with defaults, a matrix and a few steps, from a list of shards.
    #[test]
    fn the_tick_budget_and_heap_limit_fit_a_large_config_ten_times() {
        let helper = r#"
def suite_job(suite, shard, shards, image = "node:latest", needs = ["build"]):
    steps = [{"run": "npm ci"}]
    for flag in ["--ci", "--reporter=junit"]:
        steps.append({"run": f"npm test -- {suite} --shard={shard}/{shards} {flag}"})
    cigen.job("ci", f"{suite}/{shard}", image = image, needs = needs,
              env = {"SUITE": suite, "SHARD": str(shard)}, steps = steps)
"#;
        let entry = r#"
load("//lib/jobs.star", "suite_job")
for suite in ["unit", "api", "browser", "worker"]:
    for shard in range(250):
        suite_job(suite, shard + 1, 250)
"#;
        let lines = serve_lines(&[
            serde_json::json!({"evaluate": {"entries": ["jobs.star"]}}),
            serde_json::json!({"ok": entry}),
            serde_json::json!({"ok": helper}),
        ]);
        assert_eq!(lines[0]["hello"]["protocol"], PROTOCOL);
        assert_eq!(
            lines[1],
            serde_json::json!({"read_star": {"file": "jobs.star"}})
        );
        assert_eq!(
            lines[2],
            serde_json::json!({"read_star": {"file": "lib/jobs.star"}})
        );
        let done = &lines[3]["done"];
        assert_eq!(done["registrations"].as_array().unwrap().len(), 1000);
        let ticks = done["ticks"].as_u64().unwrap();
        assert!(
            ticks * 10 <= eval::TICK_BUDGET,
            "a thousand jobs took {ticks} ticks; the budget is {}",
            eval::TICK_BUDGET
        );
        let peak = eval::peak();
        assert!(
            peak * 10 <= memory::HEAP_LIMIT,
            "a thousand jobs held {peak} bytes; the limit is {}",
            memory::HEAP_LIMIT
        );
        eprintln!("a thousand jobs: {ticks} ticks, {peak} bytes of heap");
    }

    /// A file that grows a little at a time stops at the heap limit, at the statement that grew
    /// it, with the limit in the suggestion. (A single step past the ceiling is the binary's
    /// allocator's, tested through cigen in tests/starlark_config.rs.)
    #[test]
    fn a_file_that_outgrows_the_heap_limit_fails_at_its_statement() {
        let entry =
            "parts = []\nfor i in range(200):\n    parts.append(\"x\" * 4000000 + str(i))\n";
        let lines = serve_lines(&[
            serde_json::json!({"evaluate": {"entries": ["grow.star"]}}),
            serde_json::json!({"ok": entry}),
        ]);
        let failed = &lines[2]["failed"];
        assert_eq!(failed["message"], memory::exceeded(), "{failed}");
        assert_eq!(failed["file"], "grow.star");
        assert_eq!(failed["line"], 3);
        assert_eq!(failed["suggestion"], memory::suggestion());
    }
}
