---
name: rust
description: Set up a Rust toolchain and cargo cache in a cigen job with `modules: [rust]`. Use when a cigen job runs cargo, rustc or rustup, instead of writing toolchain install and cache steps by hand.
---

# The `rust` module

Add `rust` to the job's `modules:` instead of writing `rustup` and cache steps:

```yaml
jobs:
  test:
    modules:
      - rust: { components: [clippy, rustfmt] }
    inputs: ['src/**', 'tests/**']
    steps:
      - run: cargo fmt --check
      - run: cargo clippy --all-targets -- -D warnings
      - run: cargo test
```

- Pin the toolchain in `rust-toolchain.toml` rather than with `toolchain:`. The module reads the file, and setting both
  is an error.
- List only extra `components` and `targets`; ones the toolchain file names are installed already.
- For a workspace that isn't at the repository root, set `path:` to the directory with its `Cargo.toml`.
- `cache: false` leaves out the cargo cache, for jobs that don't build (a `cargo fmt --check` job).
- For one job on another toolchain than `rust-toolchain.toml` pins (a nightly `cargo fmt` job), set `toolchain:` on
  that job's module: it sets `RUSTUP_TOOLCHAIN`, which wins over the file. Don't add a plain setup step for it.
- For an MSRV job, write `toolchain: msrv` rather than reading `rust-version` with `grep` and `sed` in a step: the
  module installs `rust-version` from `Cargo.toml` (the workspace's when the crate inherits it), and a bump to it
  reruns the job. GitHub only.
- Don't add `Cargo.lock`, `Cargo.toml` or the toolchain file to `inputs`: the module adds them. Declare the job's
  sources (`src/**`, `tests/**`).
- Don't add a retry around the install: the install step already checks that `rustc`, `cargo` and the components'
  tools run, and uninstalls and installs the toolchain once more when they don't (a partial toolchain on the runner
  image). If a job fails with "still isn't installed whole after a second attempt", the runner image's toolchain is
  broken.
- Don't write `uses: Swatinem/rust-cache` or `dtolnay/rust-toolchain` steps beside the module; it adds the cache
  itself.
- For cargo tools (`cargo-hack`, `cargo-deny`, `cargo-nextest`), list them in `tools:` instead of writing a
  `uses: taiki-e/install-action` or `cargo install` step: `tools: [cargo-hack, cargo-deny@0.18]`. Leave the version off
  to follow new releases (each one reruns the job), or write an exact one (`cargo-deny@0.18.3`) to hold it. GitHub
  only.
- Leave `save_branch` unset to save from the repository's default branch, or set it to the branch your pushes merge
  into. On GitHub only it saves the cache, so pull requests restore its entries and never evict them from the
  repository's 10 GB cache. `save_branch: "*"` lets every branch save, as before (GitHub only).

Parameters: `toolchain`, `components`, `targets`, `cache`, `path`, `save_branch`, `tools`. An unknown parameter is an error that
names the closest one.
