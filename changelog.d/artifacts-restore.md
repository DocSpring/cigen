### Skipping

- On GitHub Actions under the planner, a job's `artifacts:` hands its outputs to the jobs that need it, and lets it
  skip while one of them runs. When it passes, it packs the paths into a tar, uploads it as the run artifact
  `cigen-outputs-<job>`, and saves the same tar as its pass in the Actions cache. Each job that needs it unpacks the
  outputs after its checkout: from the artifact when the job ran, from the cache entry when the plan skipped it. A
  missing output fails the job with the cause and the fix. Only files git doesn't track are handed on, so a file in the
  commit always comes from the job's own checkout, and an earlier job's untracked copy in a kept workspace is deleted
  before unpacking. A symlink, a git repository or a submodule anywhere in an output fails the producer, and a symlink
  at or above an output in the dependent's checkout fails the dependent.
  `cigen generate` warns (`GITHUB_ARTIFACTS_HANDED_TO_NO_JOB`) when a producer or a job that needs it can't take part. The job skips while a dependent runs only when nothing else
  crosses the edge (no `needs` read, download or shared cache, the `after` checks). Producer and dependents run on
  Linux runners outside containers. See the skipping docs.

### Config

- `cigen validate` also refuses an `artifacts:` path outside the checkout (`~/`, absolute, `..`), in `.git`, empty, a
  glob, git pathspec magic (a leading `:`), or with a `.` or empty part, and a step's own upload named `cigen-outputs-...` (`invalid_artifacts`).
