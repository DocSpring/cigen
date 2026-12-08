### Skipping

- A `matrix:` job is judged instance by instance, each with its entry's values in its steps, as it's generated.
  `cigen explain` and `cigen replay` no longer say that a job running `cargo +${{ matrix.toolchain }} test` or
  `cd ${{ matrix.dir }}` never skips, since each instance does skip in CI. An instance whose own directory cigen
  can't place still always runs, and replay no longer counts the job's other instances as always running because of
  it.
- `cigen validate`'s `job_never_skips` warning names the instances of a `matrix:` job that can't place a directory,
  when its other instances can skip.
