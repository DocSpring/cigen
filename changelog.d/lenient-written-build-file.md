### Upgrading

- With `strict_inputs: false`, a job whose build tool reads a build file the job wrote (`shuf a -o Makefile; make`,
  `echo … > Cargo.toml` then `cargo build`) now runs every time, as a job that runs a script it wrote does. Such a step
  was set aside before, so the job could skip. Commit the build file, or trust the step if what it writes is covered by
  the job's inputs.
