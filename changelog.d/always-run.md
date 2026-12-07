### Skipping

- `always_run: true` on a job runs it on every push, even when nothing it hashes changed (#35). The job records no
  pass, and isn't hashed with the setting, so the jobs that need it still skip on theirs. Under the planner it runs
  the jobs it `needs` as well (put a job it takes nothing from in `after`). It's not GitHub's `always()`: a job it
  needs that fails still stops it.

### Config

- `cigen validate` refuses `always_run` on a step or on a job without `inputs` (`misplaced_always_run`), and a list of
  branches, which isn't built yet.
