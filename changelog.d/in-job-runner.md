### Skipping

- A job that checks its own pass reruns when its expression `runs-on` resolves to another label on the same OS and
  architecture, such as a variable moving it from `ubuntu-22.04` to `ubuntu-24.04` (#1015). Before, it skipped on the
  old image's pass. The hash step gets the resolved runner through its `env:`. Jobs that need it rerun too, unless the
  runner reads `needs`, `strategy` or `matrix`.
