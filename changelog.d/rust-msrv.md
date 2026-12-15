### GitHub Actions

- The `rust` module's `toolchain: msrv` installs the crate's minimum supported Rust version, from `rust-version` in
  `Cargo.toml` (#805). A crate that inherits `rust-version` from its workspace gets the workspace's value, also when the crate is the
  workspace's root package or names its root with `package.workspace`. cigen reads
  the version when it hashes the job, so a bump to `rust-version` reruns the job and installs the new version without
  a regenerate. A `Cargo.toml` with no `rust-version` is an error that names the file.
