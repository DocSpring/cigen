### Skipping

- A script a step names is found from the directory the step runs in, not only the project root: its `working-directory`
  (a CircleCI run step's `working_directory`), GitHub's `defaults.run.working-directory`, or a `cd` earlier in the step
  (`cd tools && sh check.sh`, followed through several `cd`s and into directories the script creates, quotes read as the
  shell reads them, subshells, `pushd`, `popd` and `cd -` followed, a `cd` that may not run (after `&&`, in an `if`, or
  without errexit) leaving the script in both places, and backslashes as separators under PowerShell or cmd), with the
  workspace written as `${{ github.workspace }}`, `$GITHUB_WORKSPACE` or the CircleCI job's `working_directory`
  (`~/project`, `$HOME/project`, `/home/circleci/project`) counting as the root. Editing such a script used to leave the
  job skipping.
- A job with a working directory or `cd` target cigen can't place (a variable such as `$APP_DIR` or an expression, alone
  or after the workspace, a glob, a path that leaves the project, an absolute, home or temporary path, or more than 64
  directory changes in a step) now always runs, and `cigen generate` warns about it. So does a step whose script a small
  strict grammar can't read in full: it accepts plain commands, simple quotes, lists, pipes, `if`, subshells, `set -e`
  and its kin, and `cd`, `pushd` and `popd` with literal arguments, plus loops, `case`, groups, functions and the
  background when nothing inside moves, single quotes, POSIX escapes in double quotes, defaults that only read
  (`${NAME:-}`), and `echo NAME=value` into `$GITHUB_ENV` or `$BASH_ENV` with only runner directories expanded. A
  `${{ matrix.<key> }}` or a cigen command's `<< parameters.x >>` whose every value cigen knows (the matrix's lists, a
  parameter's default and each call's value, all plain words) is put in, and the step read once with each. A value cigen
  can't see (a variable, a command's output, a glob, or a `$` in text another program runs, such as `bash -c 'sh $0' x`)
  stands only where it can't name a script: an assignment, an output redirection, or the arguments of `echo`, `printf`,
  `test`, `true`, `exit`, `rm`, `mkdir`, `touch`, `tee` (not its target, but for GitHub's step summary and outputs),
  `cd` and their kin, and, quoted and as the value of a harmless option, of a short allow-list of programs whose
  arguments never name a script (`cargo build --target "$TARGET"`, `go test -run "$P"`, `rustup target add "$T"`,
  `curl -H "…"`, `docker login --password-stdin`, `git ls-files "$D"`; not unquoted, not as an option or positional
  argument, and not `cargo run`, `go run` or `--manifest-path "$X"`). `PATH` may gain only runner directories, in the
  step, through `$GITHUB_ENV` or `$BASH_ENV`, or as a `$GITHUB_PATH` line. Everything else (a here-doc, a carriage
  return, whitespace bash doesn't split on, `$[ ]`, such a value anywhere else, whatever runs it (`sh $S`,
  `cat $S | sh`, `awk -f $S`), a command substitution holding one, a command after a `|` that may run what it reads
  (anything but `cat`, `grep`, `head`, `tail`, `sort`, `uniq`, `wc`, `cut`, `tr`, `jq`, `xargs [-0] [-r] [-n N] rustfmt`
  and commands that run nothing, so `curl … | sh` always runs), a project directory on `PATH`, a program that runs what
  it's handed (`sort --compress-program`, `find -exec`, `run-parts`, `parallel`, `xargs sh`, behind a wrapper too), a
  function named like a command cigen trusts, arithmetic on a value cigen can't see (`[[ $S -eq 0 ]]`, `test -v`,
  `printf -v`, `declare -i`), a file the step writes and then runs (`echo … > gen.sh; sh gen.sh`, `dd of=`, `tee "$T"`),
  quotes, escapes, globs or braces in a shell's `-c` text, a template whose value cigen doesn't know, an expression in
  single quotes, `~+` or `~name`, `eval`, `source`, `alias`, `trap`, `shopt`, a command word that expands, another
  command's directory option, any other write to either file) makes the job always run, and a raw-text check for
  anything that could move can only refuse more. A `..` after a symbolic link in the checkout makes the job unhashable,
  so it runs. The warning shows each refused line as the step wrote it, with what to change for its reason. PowerShell
  and cmd scripts are placed only as one plain command; an unknown `shell:`, and `BASH_ENV`, `ENV` or a variable `cd`
  reads in an `env:` block, make the job always run. The steps modules add aren't read: every module parameter that
  reaches a step is checked as a plain value.
- The `playwright` module's apt clean-up runs `env $SUDO rm` and `env $SUDO chown`, so its job keeps skipping.
- With GitHub's `defaults.run.working-directory` on a job or workflow, cigen's own steps (installing cigen, hashing,
  the skip check, recording) start in the workspace root (`working-directory: ${{ github.workspace }}`). They started
  in the default directory, where they couldn't find the config, and the job failed.
