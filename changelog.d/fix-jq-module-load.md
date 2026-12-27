### Skipping

- A `jq` program that loads a module no longer lets the job skip when the module changes (#1096). A module loaded
  with `import` or `include` is a file cigen didn't follow or hash. cigen now refuses a `jq` command with a library
  path (`-L`, `--library-path`), a program held in a variable, a short option cluster with `f` or `L` in it, or the
  word `import`, `include` or `modulemeta` in its arguments. A program file given with `-f` is read as well, and the
  job always runs when the file holds one of those words. `gojq` and `jaq` are refused the same way.
