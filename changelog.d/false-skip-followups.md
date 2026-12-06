### Skipping

- The checkout on `PATH` written another way (`$HOME/work/<repo>/<repo>`, `/home/runner//work/…`, a self-hosted
  runner's `_work`) makes the job always run, where it let a bare command name run a project script cigen doesn't
  hash. An absolute `PATH` entry must be under a system or home directory, never a `work` directory under a home
  directory or a `_work` directory.
- After a write to a file cigen can't name (`> "$T"`, a path that leaves the project, a program's path outside it such
  as `~/.cargo/bin/rustfmt`), or to one a program reads without being told (a `Makefile`, `.cargo/config.toml`,
  `.git/config`, `.git/hooks/*`, `go.mod`, `package.json`, `Gemfile` and the like), any command but one that runs
  nothing or a filter makes the job always run: the file could run a script cigen doesn't hash. A loop or function is
  read again with its writes known, since its next pass runs after them.
- A variable that makes a program run another one or load files (`RUSTC_WRAPPER`, `CC`, `CARGO_TARGET_<triple>_RUNNER`,
  `CARGO_HOME`, `LD_PRELOAD`, `RUSTFLAGS`, `GOFLAGS=-toolexec=…`, `NODE_OPTIONS` and others) set to anything but a
  program by name or a path outside the checkout, or any variable a program can read set to a script, module or
  library that may be in the checkout, in the step, in `$GITHUB_ENV` or in `env:`, makes the job always run.
  `RUSTC_WRAPPER=sccache` and `BUNDLE_PATH=$PWD/vendor/bundle` still let it skip.
- A step that sets `$GITHUB_WORKSPACE`, `$RUNNER_TEMP` or GitHub's output files, or uses the old `::add-path::` or
  `::set-env::` workflow commands, makes its job always run.
