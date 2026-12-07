### Upgrading

- Every action cigen writes is now pinned to a full commit SHA, with its release tag in a comment, and moved to its
  current release: `actions/checkout` v7.0.1, `actions/cache` (restore and save) v6.1.0, `actions/download-artifact`
  v8.0.2. They run on Node.js 24, so a self-hosted runner must be version 2.327.1 or newer. A job's hash now covers
  the pins its generated steps use, so every job runs once after upgrading.
- A simple job with skipping is about 140 bytes bigger, because each pin is a 40-character SHA with its tag in a
  comment: a workflow of such jobs now warns at about 174 jobs and fails at 193 (it was 183 and 204).

### GitHub Actions

- A job's hash covers the pins of the actions its generated steps use. A cigen release reruns every job anyway (each
  hash covers cigen's version), but between two builds of the same version, such as cigen built from source, a moved
  pin reruns only the jobs that use it (the checkout is in every job).
