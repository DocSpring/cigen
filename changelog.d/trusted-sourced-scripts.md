### Skipping

- A trusted step that sources a script (`source env.sh`, `. ./env.sh`) or runs `eval` now hashes every file in the
  project (#903). cigen doesn't read that text, and it can change what the rest of the step reads. Before, a sourced
  `cd` or a sourced `docker` function could make a `docker build` read files the job didn't hash, so the job skipped
  when they changed.
