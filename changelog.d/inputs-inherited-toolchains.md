### Config

- A template or a workflow can set `toolchains` for the jobs that don't set their own (#821). A job's own list replaces
  its templates' list, and a template's replaces the workflow's. `cigen explain` says where each toolchain came from.
  `cigen validate` refuses a job whose inherited list leaves out a toolchain one of its steps runs by name
  (`unlisted_toolchain`), naming the step.
