### CircleCI

- A job on a Windows executor (a `windows.*` resource class, a Windows `machine` image, or the `circleci/windows`
  orb's executors), or one whose executor, resource class or image is a pipeline parameter, no longer gets a skip
  flow, and neither do the jobs that need it (#300). CircleCI hashes jobs in its Linux setup job, whose checkout has LF
  text, while a Windows job checks out CRLF, so a change that only changed line endings there skipped it. Its
  generated steps were also POSIX shell, which a Windows executor runs in PowerShell. `cigen generate` warns about
  each such job (`circleci_windows_executor`).
