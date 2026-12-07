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
- The write rules read the program a command runs whatever its spelling: by its path (`/bin/cp`), behind `env`, `sudo`,
  `nice`, `timeout` or `nohup`, or in the text of `sh -c` or a command substitution. `sort -o`, `uniq IN OUT` and an
  inline program (`sed`, `awk`, `perl -e`, `ruby -e`, `python -c`, `node -e`) count as writes, and a git option before
  the subcommand makes the job always run (`--git-dir`, `--work-tree`, `--exec-path`, `--namespace`), unless it is
  `-c`, `--no-pager` or one of a few others that change nothing. `>& file` and a write under `/dev/shm` count as
  writes. Text in `sh -c` or a command substitution is read word by word, so a program spelled `\cp`, run through
  `xargs` or a wrapper cigen doesn't list, or a substitution in a `for` list, is still missed.
  `git config` may also set `core.autocrlf` and `core.longpaths`, a `safe.directory` set to
  `"$GITHUB_WORKSPACE"` is read, and after a write to a log a command substitution or a background command no longer
  makes the job always run.
- A variable that makes a program run another one or load files (`RUSTC_WRAPPER`, `CC`, `CARGO_TARGET_<triple>_RUNNER`,
  `CARGO_HOME`, `LD_PRELOAD`, `RUSTFLAGS`, `GOFLAGS=-toolexec=…`, `NODE_OPTIONS` and others) set to anything but a
  program by name or a path outside the checkout, or any variable a program can read set to a script, module or
  library that may be in the checkout, in the step, in `$GITHUB_ENV` or in `env:`, makes the job always run.
  `RUSTC_WRAPPER=sccache` and `BUNDLE_PATH=$PWD/vendor/bundle` still let it skip.
- A step that sets `$GITHUB_WORKSPACE`, `$RUNNER_TEMP` or GitHub's output files, or uses the old `::add-path::` or
  `::set-env::` workflow commands, makes its job always run.
