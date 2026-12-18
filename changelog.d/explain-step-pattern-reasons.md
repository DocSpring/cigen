### Commands

- `cigen explain` gives each pattern a step adds its real reason and names the step
  ([#905](https://github.com/DocSpring/cigen/issues/905)). Before, every such pattern read "listed by a step's
  `compgen -G`", even `**` from a trusted step that sources a script. The reasons are a `compgen -G` glob, a glob or
  a directory a step cigen didn't read names, and a step that sources a script or runs `eval`. The JSON output has a
  new `step` field on those patterns.
