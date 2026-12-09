### Skipping

- An input glob matches through a tracked symbolic link to a directory, as a shell would (#517): with a link
  `linkdir`, `linkdir/**` matches every file behind it and `**/*.yml` the YAML files there, so editing one reruns the
  job. An exclude still matches each file by its own path only. Before, a glob matched nothing behind a link and the
  job skipped.
  Jobs with such globs hash differently once after upgrading.
