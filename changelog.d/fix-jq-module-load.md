### Skipping

- A `jq` program that loads a module no longer lets the job skip when the module changes (#1096). A module loaded
  with `import` or `include` is a file cigen didn't follow or hash. cigen now refuses a `jq` command with a library
  path (`-L`, `--library-path`) or the word `import` or `include` in its arguments. A program file given with `-f` is
  read as well, and the job always runs when the file holds either word.
