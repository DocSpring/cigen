### Upgrading

- **Action needed:** a job whose own steps run authenticated git against the remote after the checkout (a `git push` of
  tags or commits, fetching private submodules, a `git fetch` of other branches) now fails, because the generated
  checkout no longer leaves the job's `GITHUB_TOKEN` behind. Add `persist-credentials: true` to that job's `checkout:`
  block to keep it: `checkout: { persist-credentials: true }`.

### GitHub Actions

- Every checkout cigen generates (each job's, and the planner's) sets `persist-credentials: false` unless the job's
  `checkout:` sets it, so the job's `GITHUB_TOKEN` is no longer left in `.git/config` for every later step, and
  security linters such as zizmor no longer flag the generated workflows (`artipacked`). A job's hash reads its config
  and cigen's version, not the generated steps, so no job reruns for this beyond the release's own new hashes.
