### Skipping

- Files Ruby and shell scripts load (#631): the scripts a step runs and the files `inputs` name on their own are read
  for `require_relative`, `require "./…"`, `load` and `autoload` (with a literal path or one built from `__dir__` or
  `File.dirname(__FILE__)`), and for `.` and `source` of a literal path or one from the script's own directory. What
  they load is hashed as a derived input, followed however deep, so an edit to a helper a job's script loads now
  reruns the job. A load that climbs out of the project into the repository round it counts too, and a
  `require_relative` whose path cigen can't work out makes the job run. `cigen explain` lists each as "loaded by" its
  source.
- A loop of symbolic links where a step's script or a load leads no longer crashes cigen with a stack overflow.
