### Config

- The `rust` module's `toolchain:` beside a `rust-toolchain.toml` is no longer an error (#447): that job installs the
  channel it names and sets `RUSTUP_TOOLCHAIN`, which rustup reads before the file, so a nightly `cargo fmt` job can
  sit beside a pinned stable. Its nightly is hashed by date, as any floating channel is.
