### Skipping

- The checkout on `PATH` written another way (`$HOME/work/<repo>/<repo>`, `/home/runner//work/…`, a self-hosted
  runner's `_work`) makes the job always run, where it let a bare command name run a project script cigen doesn't
  hash. An absolute `PATH` entry must be under a system or home directory, never a `work` directory under a home
  directory or a `_work` directory.
- After a write to a file cigen can't name (`> "$T"`), or to one a program reads without being told (a `Makefile`,
  `.cargo/config.toml`, `go.mod`, `package.json` and the like), any command but one that runs nothing or a filter makes
  the job always run: the file could run a script cigen doesn't hash.
- A variable that makes a program run another one (`RUSTC_WRAPPER`, `CC`, `CARGO_TARGET_<triple>_RUNNER`, `RUSTFLAGS`,
  `GOFLAGS=-toolexec=…` and others) set to anything but a program by name or one outside the checkout, in the step, in
  `$GITHUB_ENV` or in `env:`, makes the job always run. `RUSTC_WRAPPER=sccache` still lets it skip.
