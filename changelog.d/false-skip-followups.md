### Skipping

- The checkout on `PATH` written another way (`$HOME/work/<repo>/<repo>`, `/home/runner//work/…`, a self-hosted
  runner's `_work`) makes the job always run, where it let a bare command name run a project script cigen doesn't
  hash. An absolute `PATH` entry must be under a system or home directory, never a `work` directory under a home
  directory or a `_work` directory.
- After a write to anything but GitHub's output files, a device or a log or report in the project (`.log`, `.txt`,
  `.md`, `.html` and a few more, outside `.git`, `.cargo` and the like), any command but one that runs nothing or a
  filter, or a command substitution, makes the job always run: a script, a `Makefile`, any config file, or a file in
  `$RUNNER_TEMP`, `/tmp` or the home directory could run a script cigen doesn't hash. A copy, link, move, download,
  extraction, in-place edit or git command that changes the work tree does the same, one into `.git` or `.cargo`
  makes the job always run outright, as does `git config` or `git -c` with a key that can run a program
  (`core.hooksPath`, an alias). A loop or function is read again with its writes known, since its next pass runs after
  them, and a write while a background command may still run makes the job always run.
- A variable that makes a program run another one or load files (`RUSTC_WRAPPER`, `CC`, `CARGO_TARGET_<triple>_RUNNER`,
  `CARGO_HOME`, `LD_PRELOAD`, `RUSTFLAGS`, `GOFLAGS=-toolexec=…`, `NODE_OPTIONS` and others) set to anything but a
  program by name or a path outside the checkout, or any variable a program can read set to a script, module or
  library that may be in the checkout, in the step, in `$GITHUB_ENV` or in `env:`, makes the job always run.
  `RUSTC_WRAPPER=sccache` and `BUNDLE_PATH=$PWD/vendor/bundle` still let it skip.
- A step that sets `$GITHUB_WORKSPACE`, `$RUNNER_TEMP` or GitHub's output files, or uses the old `::add-path::` or
  `::set-env::` workflow commands, makes its job always run.
