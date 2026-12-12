### CircleCI

- The `rust` module's CircleCI cache holds what the Cargo book says to cache: from `~/.cargo`, only the registry index,
  the downloaded crates and git's databases. `target/` is pruned before the save, so it holds only the dependencies'
  builds: the workspace crates (`cargo clean --workspace`) and the incremental state go. It no longer grows with every
  save. The job's steps run with `CARGO_INCREMENTAL=0` unless the job sets it, as on GitHub. The key starts
  `cargo-v2-`, so the first run after upgrading misses once.
