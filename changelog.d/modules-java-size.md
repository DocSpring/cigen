### GitHub Actions

- The `java` module's clean-up, which lists one folder per reactor pom, runs from one generated script under
  `.github/cigen/steps/` instead of being written twice into every java job. A new module makes a new script, and the
  job reruns. Jobs on Windows, or with a `checkout:` that may leave cigen's files out, run it inline.
- A job that takes a skipped producer's outputs clears, unpacks and checks them with scripts under `.github/cigen/`
  (`outputs-clear.bash`, `outputs-unpack.bash`), and a producer packs them with `outputs-pack.bash`. Each step is one
  line in the workflow instead of the whole script.
