### Skipping

- `toolchains: none` (on a job, a template or a workflow) says a job uses no toolchain: it hashes no root lockfile or
  pin, so a `Cargo.lock` or `yarn.lock` bump no longer reruns a job that only checks Markdown or shell scripts.
  `cigen validate` refuses it when a step, a command the job uses or a module runs a toolchain (`rustup`, `cargo`,
  `pnpm` and the rest), naming the toolchain, the word and the pin to list. A job that lists that toolchain's pin in
  its `inputs` (`/rust-toolchain.toml`) passes, and hashes the pin but not the toolchain's lockfiles. A toolchain only
  a script the step runs names is still hashed. `toolchains: []` is still refused, and its message now points to
  `none`.
