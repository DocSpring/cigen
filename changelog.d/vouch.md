### Skipping

- A `run:` step cigen can't read all of can be vouched for with `vouch: "<reason>"` beside its `run:` (#431): what
  cigen refused in it becomes a note, so its job can skip. The reason and the step's text are hashed, and every file the
  step names, or matches with a glob, still is. A vouch covers only its own step: one that may change directory stays
  refused, the steps after it are read as if it may have written any path outside the project, and every step after
  one that names `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV` is refused unless vouched for too. The key never reaches
  the generated workflow.

### Commands

- `cigen validate` warns about each vouched step (`vouched_step`), with its reason and what the vouch overrode;
  `--strict` doesn't fail on it. `cigen explain` lists a job's vouched steps, `cigen replay` counts them, and the
  warning for a job that always runs suggests a vouch for a step the strict reader refuses.

### Config

- `vouch` on a `uses:` step, a step that calls a command, a cache step or a `- modules:` step, inside `run:`'s mapping,
  or with an empty reason or one that isn't text, is an error naming the step.
