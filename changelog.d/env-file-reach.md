### Skipping

- The search for `$GITHUB_PATH`, `$GITHUB_ENV` and `$BASH_ENV` writes reaches further (#529): a script that the named
  one runs (three files deep), a task runner's default file (`make` a `Makefile`, `rake`, `just`, `task`, and
  `npm run` and its kin a `package.json` script), and a local composite action's `action.yml` and the scripts its steps
  name. A local action after a step that wrote one makes the job always run too, since its steps may run with a `PATH`
  cigen didn't see.
- `PERLLIB`, perl's older name for `PERL5LIB`, is read as a library path: a directory in the project makes the job
  always run, in a step's environment or written to `$GITHUB_ENV` (#529).
