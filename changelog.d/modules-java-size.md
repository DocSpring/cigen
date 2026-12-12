### GitHub Actions

- The `java` module's clean-up, which lists one folder per reactor pom, runs from one generated script under
  `.github/cigen/steps/` once the list is longer than the step that runs the script (about a dozen modules). A new
  module makes a new script, and the job reruns. Smaller reactors, jobs on Windows, and jobs with a `checkout:` that
  may leave cigen's files out run it inline.
- A job that takes a skipped producer's outputs unpacks and checks them with `.github/cigen/outputs-unpack.bash`, and a
  producer packs them with `outputs-pack.bash`. Each step is a few lines in the workflow instead of the whole script.
- Each step that runs one of these scripts checks its SHA-256 first. A script that is missing or was edited by hand
  fails the step, and so does a runner with neither `sha256sum` nor `shasum`. Every generated script stops at its first
  failing command.
- A job whose `checkout:` sets `github-server-url`, or an option cigen doesn't know, runs cigen's scripts inline, since
  its checkout may not hold this commit's `.github/cigen/`.

### Upgrading

- Every job that uses the `java` module reruns once after upgrading, on GitHub and on CircleCI: the module's steps
  changed, so their hashes did too.
