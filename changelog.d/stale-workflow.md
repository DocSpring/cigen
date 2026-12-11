### Skipping

- A job whose config changed since its workflow was generated now runs and records no pass a later run uses, with a
  warning to run `cigen generate` (#671). That covers an edited `.cigen/`, a data file a `.star` script reads, and every job that
  needs a stale job.
  Before, the stale workflow ran the old definition and recorded its pass under the new one's hash, so the job skipped
  once the workflow was regenerated and the new definition never ran. Jobs whose definitions didn't change still skip.
  Every generated hash step and planner job list now carries the job's definition digest.
