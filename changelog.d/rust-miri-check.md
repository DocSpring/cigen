### Install

- The `rust` module checks Miri with `cargo miri --version`. 0.8.0 ran `cargo-miri --version`, which exits 1 when
  run by itself, so every job that added the `miri` component failed at "Install Rust toolchain".
