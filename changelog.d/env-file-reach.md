### Skipping

- The search for `$GITHUB_PATH`, `$GITHUB_ENV` and `$BASH_ENV` writes reaches further (#529). It follows every file a
  script names, however deep, including one by the script's own directory (`$(dirname "$0")/b.sh`,
  `$GITHUB_ACTION_PATH`); a nested script by a directory cigen can't see makes the job always run. It reads the files
  of a task runner the step or a nested script runs, in each directory it may run in (`cd sub; make`,
  `npm --prefix sub run`, `npm -w`): a `Makefile`, a `Rakefile` with `rakelib/` and Rails' `lib/tasks/` (for `rake`,
  `bin/rake` and `bin/rails`), a `justfile`, a `Taskfile.yml` and a `package.json`. A local composite action's steps
  are read in order, nested local actions included: a write there (or `::add-path::`) changes the job's later steps,
  and a step of the action after it makes the job always run.
- A Markdown, reStructuredText or AsciiDoc file a script names (a `CHANGELOG.md` the script reads) is searched for its
  code blocks alone when the script only reads it (`grep`, `cat`, `awk`), so prose mentioning `$GITHUB_PATH` leaves the
  job skipping (#529). Any other mention reads it whole: `sh README.md`, `. ./notes.md`, a pipe into a shell, a copy
  that's run, a Makefile's `include`.
- A file a step reaches that isn't UTF-8 is read too (#529): as Latin-1, and when it holds a NUL as UTF-16 of either
  byte order at either alignment, each reading searched and its names followed (a script with a NUL, a UTF-16
  PowerShell script, a compiled helper, a `.pyc`). An image or fixture that holds none of the names leaves the job
  skipping. Compressed files (`.jar`, `.zip`, `.gz`) aren't searched.
- A nested script's names and task runners are looked up where the step runs it too: after `cd sub && sh ../tools/a.sh`,
  `make` in `a.sh` reads `sub/Makefile` (#529). So are those of every file reached after a nested file moves
  (`cd sub; sh ../tools/b.sh` in a script, a `Makefile` recipe or a `package.json` script, `make -C sub`,
  `npm --prefix sub`, `uv --directory sub`, `env --chdir sub`), all the way down, and a move to a directory with a
  variable, a command substitution or a home directory's `~` in it (`cd "$D"`, `make -C $(SUBDIR)`, `cd ~/src`) makes
  the job always run.
- A file inside a submodule that a step or a nested script runs, named directly or through a tracked link, makes the
  job always run (#529): cigen doesn't read inside a submodule.
- `PERLLIB`, perl's older name for `PERL5LIB`, is read as a library path, and `PERL_USE_UNSAFE_INC`, which puts `.` in
  perl's `@INC`, makes the job always run, in a step's environment, inline or written to `$GITHUB_ENV` (#529).

### Commands

- `cigen validate` reads git's listings and each step file's environment-file facts once for all jobs instead of once
  per job, so a large project validates several times faster (mastodon: 19 s to 3 s).
