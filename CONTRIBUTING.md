# Contributing to cigen

Thanks for helping. Bug reports and "I tried cigen on my repo" reports are as useful as code right now: use the issue
templates.

Before you start, read [internal_docs/STATUS.md](internal_docs/STATUS.md) for what works today and its known problems,
and [internal_docs/DIRECTION.md](internal_docs/DIRECTION.md) for where cigen is going. For anything bigger than a fix,
open an issue first so we can agree on the approach.

## Setup

- Rust: `rust-toolchain.toml` pins the version, and rustup installs it on first build.
- `protoc` (the protobuf compiler): `brew install protobuf` on macOS, `apt-get install protobuf-compiler` on Debian
  and Ubuntu. The plugin protocol is generated from `proto/plugin.proto`.
- [Task](https://taskfile.dev) runs the checks.
- Node and pnpm, then `pnpm install`. It installs the git hooks (lefthook) and the formatters they run (prettier and
  biome). The hooks format staged files and run the checks before each commit. Never skip them with `--no-verify`; fix
  what they report. Each git worktree needs its own `pnpm install`: in one without it, the hook fails and says so.

## The dev loop

1. Write a test that fails first, then make it pass.
2. Run `task ci`, which runs the lint (typos and actionlint, at the versions `scripts/tool` pins), clippy with warnings
   as errors, and `cargo test --workspace`. It must pass with no warnings. Formatting isn't checked there or in CI: the
   commit hook formats staged files and stages the result. CI runs the tests in three shards with cargo-nextest
   (`scripts/tool cargo-nextest nextest run --workspace --all-features --partition hash:1/3`, then `2/3` and `3/3`),
   which runs every test binary's tests in parallel; the first shard also runs the doctests, which nextest doesn't.
3. If you changed behaviour, update `internal_docs/STATUS.md` in the same commit. It describes the code as it is; plans
   go in DIRECTION.md.
4. Open a pull request against `main` with what you changed and how you tested it.

Integration tests are modules of one test crate, `tests/it/` (`main.rs` declares each, and `tests/support/` is its
shared module), so a change to `src/` links one test binary, not one per file. Add a test file as `tests/it/<name>.rs`
with a `mod <name>;` line in `main.rs`, and run it with `cargo test --test it <name>::`. A module that uses Unix-only
APIs throughout is `#[cfg(unix)]` in `main.rs`, since the Windows job compiles the crate. A test that changes
process-wide state (environment variables, the current directory) stays a crate of its own in `tests/`, as
`tests/store_http_proxy.rs` does: the other tests share its process under `cargo test`.

Dev and test builds carry line tables only (file and line in backtraces) for cigen's own crates and no debug info for
dependencies, which keeps each test binary small. To step through code in a debugger, build with
`CARGO_PROFILE_DEV_DEBUG=true` (`CARGO_PROFILE_DEV_DEBUG=true cargo test --test it --no-run`).

### Generated files

- **Golden fixtures.** Each fixture in `integration_tests/<fixture>/` holds a `.cigen/` config and the output cigen
  generates for it. `tests/it/golden_fixtures.rs` checks they match exactly. After an intended change, refresh them with
  `CIGEN_UPDATE_GOLDEN=1 cargo test --test it golden_fixtures::` and review the diff before committing.
- **JSON schemas.** `schemas/v1/` is generated from the config types in `src/schema/`. Refresh it with
  `CIGEN_UPDATE_GOLDEN=1 cargo test --test it json_schema::`.
- **CLI snapshots.** `tests/cmd/*.trycmd` hold the exact output of cigen commands, run by `tests/it/cli.rs`. After an
  intended change to help text or output, refresh them with `TRYCMD=overwrite cargo test --test it cli::cli_coverage`
  and review the diff before committing.
- **cigen's own CI.** `.github/workflows/` is generated from `.cigen/`, so never edit it by hand. Change `.cigen/`, then
  run `cargo build --workspace && cargo run -- generate --config .cigen` (the build matters: `cargo run` alone doesn't
  rebuild the provider binaries) and commit both.

Generated output must be deterministic: never iterate a `HashMap` or `HashSet` to produce it.

### Testing skips with mockci

Golden files only prove the output didn't change. To prove a job skips or runs when it should, the tests in
`tests/it/skip_scenarios.rs` and `tests/it/derived_inputs.rs` generate a workflow for a throwaway repository and run it in
mockci (`crates/mockci`), a GitHub Actions simulator with a model of the cache. They change a file, run the workflow
again, and assert what ran. [internal_docs/MOCK_CI.md](internal_docs/MOCK_CI.md) explains what it models.

## The false-skip rule

A job that skips when its inputs changed is the worst bug cigen can have: it turns a real failure into a green check.
When you touch hashing, cache keys, derived inputs or skip conditions, add a test that changes an input and asserts that
the job runs. When in doubt, include more inputs: an extra input costs a rerun, a missing one hides a failure.

## This repository is public

cigen is MIT licensed and public. Don't copy private configuration into it, including fixtures, docs and examples:
no company-internal job names, hostnames, secrets or CI config from your employer or clients. Write fixtures from
scratch, with made-up names.

## Code style

- Keep files under about 300 lines; split a file into modules as it grows.
- Errors fail fast and say what to change. No silent defaults.
- Add dependencies with `cargo add`, and look up current versions rather than writing them from memory.
- Shell scripts are POSIX `sh` and run on both macOS and Linux.

[CLAUDE.md](CLAUDE.md) has the full rules. Coding agents read it, and they apply to everyone.
