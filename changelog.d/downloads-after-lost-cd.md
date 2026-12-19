### Skipping

- A download after a `cd` that leaves the project makes the job run under `strict_inputs: false` in three more forms: a
  later `cd` out of a temporary directory (`cd /tmp && cd ..`), `..` inside an absolute path (`cd /tmp/../etc`), and a
  `cd` to a variable cigen can't see (`cd "$RUNNER_TOOL_CACHE"`).
