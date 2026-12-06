### Skipping

- A job's `after:` lists jobs that must succeed first but give it nothing it uses: no outputs, artifacts, caches or
  workspace. They're generated and hashed like `needs`, but under the planner (`skip: planner`, and skipping CircleCI
  pipelines) a job that runs no longer makes a passed job in its `after` run too: a frontend build that needs its e2e
  tests and runs after the unit-test shards no longer reruns the shards when only the e2e tests changed. The commands
  `cigen generate` and `cigen validate`, and `cigen plan` for GitHub workflows, refuse an `after` job the dependent
  can be seen to take something from (`after_consumed`: a `needs.<job>` read; an artifact download or a cache
  restore that could find what it, or a job upstream of it, uploads or saves; the `cigen_install` job; or on CircleCI
  an attached workspace it persists), and say to move it to `needs`. On CircleCI, `generate` and `validate` also
  refuse an approval upstream of an `after` job that the dependent doesn't need itself (`after_approval`), which
  would be left out with it and let the dependent run unapproved; an approval in `after` itself still holds the job
  back. The command `cigen explain` lists `after` jobs apart from needs, the plan says why one skipped while its
  dependent ran, and `cigen replay` lets a job in a running job's `after` skip, and lists each job that ran for a job
  that needs it (`ran_for`) and each that skipped while a job with it in its `after` ran (`skipped_while`). A job
  the planner leaves out waits for `cigen_plan` as well, so it still runs when a job in its `after` is planned to
  skip.
