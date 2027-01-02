### CircleCI

- On CircleCI, a module's unset `save_branch` now follows `default_branch`. Before, it was `main` whatever
  `default_branch` said, so in a `master` repository the `ruby`, `playwright`, `java` and `kache` modules never restored
  the default branch's cache. Changing `default_branch` changes the cache steps, so it reruns the job (#1090).
