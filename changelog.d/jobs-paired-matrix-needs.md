### Config

- A job's `needs` (and `after`) can name one instance of a matrix job (`build-amd64`), and a matrix job's needs can read
  its own matrix (`needs: ['build-${{ matrix.arch }}']`), so each instance waits only for its pair. A value job names
  can't hold is cleaned as instance names are (`3.2` names `build-3_2`), and `after` can't name an instance the paired
  `needs` already wait for.
- A job whose id is also the name of another matrix job's instance is an error (`defined_twice`): a need on that name
  could mean either.

### Skipping

- A job that waits for only some instances of a matrix job hashes just those: `test-amd64` reruns when `build-amd64`
  does, not when `build-arm64` does. This includes a job that `stage_prefix` points at its own stage's instances: its
  hash changes once on upgrading, and so do the hashes of the jobs downstream of it, which rerun once.
- A job whose stage comes from its matrix row (`matrix: [{ stage: post }]`), in a stage with `needs`, now hashes the
  jobs that stage waits for. Before, it hashed none of them, so it could skip when one of them changed. Its hash, and
  those of the jobs after it, change once on upgrading.
