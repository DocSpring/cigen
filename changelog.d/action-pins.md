### Upgrading

- Every action cigen writes is now pinned to a full commit SHA, with its release tag in a comment, and moved to its
  current release: `actions/checkout` v7.0.1, `actions/cache` (restore and save) v6.1.0, `actions/download-artifact`
  v8.0.2. They run on Node.js 24, so a self-hosted runner must be version 2.327.1 or newer. A job's hash now covers
  the pins its generated steps use, so every job runs once after upgrading.
- A simple job with skipping is about 140 bytes bigger, because each pin is a 40-character SHA with its tag in a
  comment: a workflow of such jobs now warns at about 174 jobs and fails at 193 (it was 183 and 204).

### GitHub Actions

- A pin bump reruns only the jobs whose generated steps use that action (the checkout reruns every job).
