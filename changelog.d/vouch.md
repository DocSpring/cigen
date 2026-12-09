### Skipping

- A `run:` step cigen can't read all of can be vouched for with `vouch: "<reason>"` beside its `run:` (#431): what
  cigen refused in it becomes a note, so its job can skip. The reason and the step's text are hashed, and every file the
  step names still is, from where it runs too (`"$PWD/tools/m.sh"`, `${PWD}/…`, `$(pwd)/…`), as are the files a glob
  among its words matches and every file under a project directory it names (`cp -r tools /opt/tools`). A step that
  may change directory stays refused, as does one whose text may write settings a later step reads (`git config`,
  `.git/`, `.npmrc`, `npm config` and the like).
- A vouch covers that step only, not what it leaves behind. cigen didn't see what the rest of it wrote (a project file,
  a program on `PATH`, a `.pth` file), so every later step that runs anything makes the job run unless it's vouched for
  too or moved before it, and every step after one whose text names `$GITHUB_ENV`, `$GITHUB_PATH`, `$BASH_ENV` or a
  workflow command is refused unless vouched for too. A later `uses:` step (an action, local or `docker://`) or
  `- modules:` step can't hold a vouch and may run a program the vouched step replaced, so it makes the job run until
  it moves before the vouched step, and so does a step a module adds at the end of the job that runs in its shell
  (kache's `Stop kache` on CircleCI), which can't move. A vouched step in a command counts before every step of the
  job, whatever the order. The key never reaches the generated workflow.

### Commands

- `cigen validate` warns about each vouched step (`vouched_step`), with its reason, what the vouch overrode and the
  later steps it makes run; `--strict` doesn't fail on it. `cigen generate` names the jobs that skip only on a vouch,
  and each later step a vouch makes run, as `cigen explain` does with the job's vouched steps. `cigen replay` counts
  them, and the warning for a job that always runs suggests a vouch for a step the strict reader refuses.

### Config

- `vouch` on a `uses:` step, a step that calls a command, a cache step or a `- modules:` step, inside `run:`'s mapping
  or anywhere else inside a step (a `with:`, an `env:`), or with an empty reason or one that isn't text, is an error
  naming the step, as is a misspelt key such as `vouches:` beside `run:`.
