### Skipping

- A brace group in an input glob (`src/{a,b}/**`) stands for each of its alternatives, in includes, excludes, input
  groups, `hash --pattern` and Starlark's `repo.glob`. Before, git read the braces as plain characters, so the glob
  matched nothing and a job whose inputs used one skipped when those files changed (#687). A group inside another, or a
  brace without its pair, is now an error. So is a pattern that matches nothing through its braces but names a file with braces in its name
  (`lit/{x}.txt`): write `lit/\{x\}.txt` for that file.
