### Skipping

- A step that sources a script of version pins (`source scripts/versions.sh`) no longer hashes every file in the project
  (#904). When every line of the script is a comment or `export NAME=value` with a plain value, cigen reads the step as
  if it didn't source it, and the script becomes an input of the job. Any other script still hashes every file, as
  since #903.
