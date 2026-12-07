### Config

- A job's `needs` (and `after`) can name one instance of a matrix job (`build-amd64`), and a matrix job's needs can read
  its own matrix (`needs: ['build-${{ matrix.arch }}']`), so each instance waits only for its pair.

### Skipping

- A job that waits for only some instances of a matrix job hashes just those: `test-amd64` reruns when `build-amd64`
  does, not when `build-arm64` does. This includes a job that `stage_prefix` points at its own stage's instances, whose
  hash changes once on upgrading.
