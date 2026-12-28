### CircleCI

- `cigen validate` no longer gives the `needs_force_runs` warning for a job that restores a cache or attaches a
  workspace inside one of the project's `commands`, called directly or through another command.
