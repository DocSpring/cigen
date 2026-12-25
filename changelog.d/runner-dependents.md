### Skipping

- A job that needs one whose `runs-on` reads `needs`, `strategy` or `matrix` reruns when that runner moves to another
  label (#1019). The runner's job publishes what it resolved to as a job output, and the jobs that need it, directly
  or through others, hash that value. An empty value runs the job. Under `skip: planner` the planner leaves those jobs
  out, since it runs before the runner is picked, and `cigen explain` names the runner.
