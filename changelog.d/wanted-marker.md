### CircleCI

- A failed plan no longer passes silently after a flag set by a pipeline parameter switched a job on. The setup job
  continued without that job, and only a flag the commit's subject set made it and `cigen_gate` fail. A flag set
  either way now does (#828).
