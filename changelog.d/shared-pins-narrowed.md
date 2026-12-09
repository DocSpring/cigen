### Skipping

- A job that lists `toolchains` hashes only its tools' part of `mise.toml`, `.mise.toml` and `.tool-versions` (#555):
  the pins of its toolchains and of any other tool its steps name, and every other part of a mise file (`[env]`,
  `[tasks]`). A Rust job no longer reruns when `mise.toml` pins a newer shellcheck it never runs. A job without
  `toolchains` hashes the whole of each file, as before; a narrowed job whose project has one of these files hashes
  differently once after upgrading.
