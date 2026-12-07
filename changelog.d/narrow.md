### Skipping

- A job can hash only its own toolchains' lockfiles and pins, so a `yarn.lock` change no longer reruns a job that only
  runs `cargo`. List them on the job, `toolchains: [ruby, node]`: it then hashes the root lockfiles and pins of the
  listed toolchains, its modules' toolchains, and every toolchain whose command stands in its steps, the scripts they
  name or the `package.json` scripts it runs. You vouch for the list: cigen can't see what a program starts, so a job
  whose `bin/rails assets:precompile` runs `yarn` needs `toolchains: [ruby, node]`, or it skips when `yarn.lock`
  changes. Without the key a job hashes every toolchain's files, as before, and its hash doesn't change.
- `cigen explain <job>` lists each toolchain, whether the job hashes its files, and why.
