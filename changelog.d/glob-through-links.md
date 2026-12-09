### Skipping

- An input glob that reaches inside a tracked symbolic link to a directory (`linkdir/**` with a link `linkdir`, or
  `**/*.yml`) counts the link, and with it every file the directory holds, so editing a file behind the link reruns
  the job (#517). Before, the glob matched nothing there and the job skipped. Jobs with such globs hash differently
  once after upgrading.
