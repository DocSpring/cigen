### Skipping

- Depot's runner labels name their platform, in `cigen generate`, the planner and `cigen replay`: `depot-windows-*` is
  Windows and `depot-macos-*` an Arm Mac (both used to count as Linux, so a Windows run could count as skippable), and
  `depot-ubuntu-*-arm` with a size (`-arm-16`) is Arm. A job's `image: depot-ubuntu-24.04` is now `runs-on`; it used
  to become a container image. A `depot-` label Depot doesn't document is a runner cigen can't resolve.
