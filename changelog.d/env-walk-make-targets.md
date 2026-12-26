### Skipping

- `make X` in a step now leads the search for `$GITHUB_ENV`, `$GITHUB_PATH` and `$BASH_ENV` writes only to the recipes
  make can run for X: X's own, its prerequisites' and those of a literal recursive `$(MAKE) Y`. A write in another
  target's recipe no longer makes a later step's inputs unknown. Every line make reads as it parses the file is still
  searched. The whole makefile is read when cigen can't tell what runs: an option other than `-j`, `-k`, `-s`, `-B` and
  `--no-print-directory`, a computed or missing goal, `MAKEFLAGS` or `MAKEFILES` in the step's or the job's `env:`, an
  `include`, a `SHELL`, a pattern, suffix or double-colon rule for a target it reaches, a prerequisite with no rule of
  its own, and a few more. make also reads only the first of `GNUmakefile`, `makefile` and `Makefile` that exists, and
  so does the search.
