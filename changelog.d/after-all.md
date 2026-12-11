### Config

- A job with `after_all: true` waits for every other job in its workflow, as if each were in its `after`. Use it for a
  deploy, an approval or a "pipeline passed" notice that should wait for the whole of CI. Other `after_all` jobs,
  CircleCI approvals and jobs that wait for this one are left out, and `gates: false` leaves out a job that only
  reports. A job the plan skips drops out of the wait, as from any `after`. `cigen explain` marks the jobs it added.
