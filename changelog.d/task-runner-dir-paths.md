### Skipping

- A script a task file names from its own directory is followed: make's `$(CURDIR)/scripts/env.sh` in a makefile, and
  Ruby's `"#{__dir__}/scripts/env.sh"`, `File.join(__dir__, …)` or `File.expand_path(…, __dir__)` in a Rakefile or a
  `.rake` file. Before, an environment-file write in such a script went unseen.
