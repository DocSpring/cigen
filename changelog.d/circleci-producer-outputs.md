### CircleCI

- A job with `artifacts:` hands its outputs to the jobs that need it. After its own steps it checks and packs them,
  and passes them on through the workspace. When it records its pass, it also saves them in a cache entry of their
  own, just before the pass. A job that needs it unpacks the outputs after its checkout, and fails if one is missing.
  Both jobs must run in a Docker image on CircleCI's cloud, with bash and GNU tar. A step checks for both and names
  the fix. `cigen generate` warns (`CIRCLECI_ARTIFACTS_HANDED_TO_NO_JOB`) about a job that can't take part. Restoring
  the outputs when the plan skips the producer comes next.

### Config

- `cigen validate` refuses two jobs whose `artifacts:` overlap when one job needs both. The second job's outputs would
  replace the first's files in that job's checkout.

### Commands

- An `--after` or `--restores` edge that `cigen plan --circleci-continue` can't use names its flag, and says when a
  job doesn't exist.
