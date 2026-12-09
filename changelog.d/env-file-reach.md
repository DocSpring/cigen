### Skipping

- The search for `$GITHUB_PATH`, `$GITHUB_ENV` and `$BASH_ENV` writes reaches further (#529). It follows every file a
  script names, however deep, including one by the script's own directory (`$(dirname "$0")/b.sh`,
  `$GITHUB_ACTION_PATH`); a nested script by a directory cigen can't see makes the job always run. It reads the files
  of a task runner the step or a nested script runs, in each directory it may run in (`cd sub; make`,
  `npm --prefix sub run`, `npm -w`): a `Makefile`, a `Rakefile` with `rakelib/` and Rails' `lib/tasks/` (for `rake`,
  `bin/rake` and `bin/rails`), a `justfile`, a `Taskfile.yml` and a `package.json`. A local composite action's steps
  are read in order, nested local actions included: a write there (or `::add-path::`) changes the job's later steps,
  and a step of the action after it makes the job always run.
- A file a step reaches that isn't UTF-8 (a Latin-1 script, a UTF-16 PowerShell one, a compiled helper) is searched
  as Latin-1 and as UTF-16, and the names it holds followed (#529). An image or fixture that holds none of the three
  names leaves the job skipping.
- `PERLLIB`, perl's older name for `PERL5LIB`, is read as a library path, and `PERL_USE_UNSAFE_INC`, which puts `.` in
  perl's `@INC`, makes the job always run, in a step's environment, inline or written to `$GITHUB_ENV` (#529).
