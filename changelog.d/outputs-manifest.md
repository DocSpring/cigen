### GitHub Actions

- A job that unpacks a producer's `artifacts:` now fails when the tar was cut short. tar unpacks a tar cut at a file
  boundary without an error, so the job could run with part of the outputs. The producer's tar now ends with a list of
  what it packed, and the job checks that list before unpacking anything.

### CircleCI

- A job that unpacks a producer's `artifacts:` now fails when the tar was cut short, as on GitHub Actions.
