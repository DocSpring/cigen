### Upgrading

- Jobs that use the `rust` module get a new hash once on upgrading, since the install step's text changed, and run once.

### Config

- The `rust` module's install step checks that `rustc`, `cargo` and the tools of the components the job asked for
  run after installing. If the install or a check fails, as when the runner image already holds part of the toolchain
  ("detected conflict: 'bin/cargo-clippy'") or a tool is missing, it warns, uninstalls the toolchain and installs it
  once more. If that also fails, the step fails with "still isn't installed whole after a second attempt". When the
  uninstall fails, it removes only the toolchain's own directory.
- A `toolchain:` that starts with `.` is refused: rustup never names a toolchain that way.
