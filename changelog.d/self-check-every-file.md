### CircleCI

- `setup_options: { self_check: { enabled: true } }` now compares every file `cigen generate` writes, not only
  `.circleci/config.yml`. A commit that leaves `.circleci/main.yml` stale, such as a bot bumping a file the config reads
  without regenerating, fails the setup job, with a diff of each stale file. Any failure of the check fails the job.
  With `commit_on_diff: true`, every regenerated file is committed, and nothing else: it used to stage the whole
  checkout.
