### Skipping

- On GitHub Actions under the planner, a job's `artifacts:` hands its outputs to the jobs that need it, and lets it
  skip while one of them runs. When it passes, it packs the paths into a tar, uploads it as the run artifact
  `cigen-outputs-<job>`, and saves the same tar as its pass in the Actions cache. Each job that needs it unpacks the
  outputs after its checkout: from the artifact when the job ran, from the cache entry when the plan skipped it. A
  missing output fails the job with the cause and the fix. The job skips while a dependent runs only when nothing else
  crosses the edge (no `needs` read, download or shared cache, the `after` checks). Producer and dependents run on
  Linux runners outside containers. See the skipping docs.

### Config

- `cigen validate` also refuses an `artifacts:` path outside the checkout (`~/`, absolute, `..`), and a step's own
  upload named `cigen-outputs-...` (`invalid_artifacts`).
