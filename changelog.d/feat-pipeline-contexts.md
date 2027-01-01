### CircleCI

- A job's context can depend on the kind of pipeline: an entry of `circleci: { context }` may be
  `{ name, when: { pushes, tags, pull_requests, schedules, manual } }`, attached only in the pipelines its `when:`
  names (#1119). The job keeps one workflow entry. The contexts it was given go into its hash, so a pass with a context
  never skips the job in a pipeline without it. `trust: '<why>'` leaves a context out of the hash.
- When the setup job continues without a plan, its failure message names the jobs it left out and what each was
  waiting on: a commit flag, the pipeline's kind, a comparison with main or the pipeline's contexts (#1120).
