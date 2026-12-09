### Skipping

- A write target with `..` is read from where the command runs, its step's `working-directory` and any `cd` included
  (#551): `cp app ../build/app` from `server/` writes in the project, and no longer makes the job always run. A
  symbolic link's text is read from the link's own directory, as the system reads it:
  `ln -s ../build/models data/models` links inside the project, and `ln -s ../x models` from the root still makes the
  job always run.
