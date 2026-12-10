### Skipping

- Files Ruby and shell scripts load (#631): a hashed Ruby or shell file's `require_relative`, `load` and
  `File.expand_path("…", __dir__)` loads, and its `.` and `source` of a literal path or one from the script's own
  directory (`$(dirname "$0")`, `${0%/*}`, `BASH_SOURCE`, `cd … && pwd`, `realpath`, or a variable holding one), are
  hashed as derived inputs, followed however deep. An edit to a helper a job's script loads now reruns the job.
  `cigen explain` lists each as "loaded by" its source.
