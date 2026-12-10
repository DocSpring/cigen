### Config

- A job's `when_skipped:` lists steps that run in its place when it skips, for a service that expects a report from the
  job on every commit (GitHub Actions only). Under the planner they run in a job of their own, `cigen_skipped_<job>`,
  with the job's runner, environment, secrets, matrix and own `if`, which the gate needs: a stand-in that fails fails the gate. Under
  `skip: in_job` the job runs them itself. `checkout: true` checks the repository out first. The steps aren't in the
  job's hash, and the stand-in never records a pass. `cigen validate` refuses one that can never run or that reads
  what the skipped job makes (`invalid_when_skipped`), and one in a config that generates for CircleCI.
