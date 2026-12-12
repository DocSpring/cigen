### Skipping

- A trusted step that names `.` under its own `working-directory` (`pip install -e .` run by a program cigen can't
  read) hashes that directory, `<dir>/**`, rather than every file in the project (#692). The root was counted as
  well, because the job starts there, so such a job ran on every commit. A step that may change
  directory (`cd`, `eval` and the like) still hashes `.` from every directory it may be in.
