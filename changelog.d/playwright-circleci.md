### CircleCI

- The `playwright` module works on CircleCI. It caches the browsers and, with `deb_cache`, the system packages' `.deb`
  files, as on GitHub. Each branch saves both caches under its own name and restores its own, then `save_branch`'s,
  never another feature branch's. A job's hash is the same on both providers, so a new Playwright in the lockfile
  reruns it on either.
