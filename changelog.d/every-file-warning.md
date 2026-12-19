### Commands

- `cigen generate` and `cigen validate` warn when a step makes its job hash every file in the project
  ([#917](https://github.com/DocSpring/cigen/issues/917)). That happens with a trusted step that sources a script or
  runs `eval`, or one that names the project's root. The warning (`step_hashes_every_file`) names the job, the step and
  the reason, and counts the jobs that depend on it, since they rerun with it.
