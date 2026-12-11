### Config

- `cigen generate` and `cigen validate` warn about an `after_all` job with nothing left to wait for, and about
  `gates: false` in a workflow with no `after_all` job. When an `after` check fails on a job `after_all` added, the
  error says so and suggests `gates: false` or `after_all: true` on that job.
