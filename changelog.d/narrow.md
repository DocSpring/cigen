### Skipping

- A job can hash only its own toolchains' lockfiles and pins, so a `yarn.lock` change no longer reruns a job that only
  runs `cargo`. State `narrow_inputs: true` or `toolchains: [ruby, node]` on the job: it then hashes the root lockfiles
  and pins of its modules' toolchains, the listed ones, and every toolchain whose command stands in its steps, the
  scripts they name or the `package.json` scripts it runs. cigen can't see what a program starts, so a job whose
  `bin/rails assets:precompile` runs `yarn` needs `toolchains: [ruby, node]`, or it skips when `yarn.lock` changes.
  Without either key a job hashes every toolchain's files, as before.

### Config

- The top-level `narrow_inputs: true` narrows only jobs that run none of the project's code: every command starts
  nothing else, is a toolchain's command such as `cargo fmt` or `bundle install`, or is a `package.json` script made
  of those. A build or test command (`cargo test`, `bundle exec rspec`, `pip install .`) leaves the job alone, so the
  default narrows few jobs; `toolchains` on a job is how to narrow the rest. A job left alone keeps every toolchain's
  files, and `cigen validate` and `cigen generate` name it in one warning, `narrow_inputs_left_a_job_alone`.
  It knows each program's options: an option it doesn't know (`tar --to-command`, `poetry -n run`,
  `uv run --group test pytest`) leaves the job alone too, as do a package script given arguments of its own, every
  script npm runs on install, a `.pnpmfile.cjs` and a cargo alias.
- `cigen explain <job>` lists each toolchain, whether the job hashes its files, and why.
