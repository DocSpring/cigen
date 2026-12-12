### CircleCI

- A job with `artifacts:` hands its outputs to the jobs that need it. After its own steps it checks and packs them,
  and passes them on through the workspace. When it records its pass, it also saves them in a cache entry of their
  own, just before the pass. A job that needs it unpacks the outputs after its checkout, and fails if one is missing.
  Both jobs must run in a Docker image on CircleCI's cloud. Restoring the outputs when the plan skips the producer
  comes next.

### Commands

- An `--after` or `--restores` edge that `cigen plan --circleci-continue` can't use names its flag, and says when a
  job doesn't exist.
