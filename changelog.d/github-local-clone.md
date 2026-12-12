### GitHub Actions

- `local_clone:` keeps a bare mirror of the repository on self-hosted runners, and each job's checkout borrows its
  objects, so it fetches only what the mirror lacks. A step before the checkout updates the mirror under a lock with
  a timeout, and gives up without failing the job when anything goes wrong. A step after it fails the job unless the
  checkout is exactly the commit under test, re-hashing the commit and every file, since a job on the runner could
  rewrite the mirror's objects. It runs on Linux only, skips pull requests from forks, and is refused on
  `pull_request_target` workflows and on jobs checking out another `ref` or `repository`. The setting isn't in any
  job's hash. See [local clone](https://cigen.dev/docs/local-clone/).
