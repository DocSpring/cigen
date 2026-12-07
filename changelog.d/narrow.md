### Skipping

- A job can hash only its own toolchains' lockfiles and pins, so a `yarn.lock` change no longer reruns a job that only
  runs `cargo`. State `narrow_inputs: true` or `toolchains: [ruby, node]` on the job: it then hashes the root lockfiles
  and pins of its modules' toolchains, the listed ones, and every toolchain whose command stands in its steps, the
  scripts they name or the `package.json` scripts it runs. cigen can't see what a program starts, so a job whose
  `bin/rails assets:precompile` runs `yarn` needs `toolchains: [ruby, node]`, or it skips when `yarn.lock` changes.
  Without either key a job hashes every toolchain's files, as before.

### Config

- The top-level `narrow_inputs: true` narrows every job whose every command cigen knows: one that starts nothing
  else, a toolchain's own command, or a `package.json` script made of those. It trusts a toolchain's build and test
  commands (`cargo test`, `bundle exec rspec`, `pip install .`) to start no other toolchain's tools. A job that runs
  anything else keeps every toolchain's files, and `cigen validate` and `cigen generate` name it in one warning,
  `narrow_inputs_left_a_job_alone`.
- `cigen explain <job>` lists each toolchain, whether the job hashes its files, and why.
