### Skipping

- A step that sets `APT_CONFIG` to a project file (for one command, with `export` or `env`, or in `$GITHUB_ENV`) makes
  its job always run, as apt's `-c` does: apt's configuration can make it run a program from the checkout. Before, the
  job could skip after that program changed (#440).
