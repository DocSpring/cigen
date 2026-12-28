### CircleCI

- `cigen validate` no longer gives the `needs_force_runs` warning for a job with a `restore_cache` or
  `attach_workspace` step of its own. cigen can't tell what such a step reads, and following the warning's advice would
  leave the job on a cache or workspace from an earlier pipeline.
- The `needs_force_runs` warning now says the job takes nothing cigen knows of from the need. It names both ways out:
  `after` when the job takes nothing, or the need's `artifacts` when the job takes files the need makes.
