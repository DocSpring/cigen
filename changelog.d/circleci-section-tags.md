### CircleCI

- A command's steps may use CircleCI's section tags around a boolean parameter, such as `<<# parameters.wait >>`
  and the inverted `<<^ parameters.wait >>` (#812). Before, `generate` failed with an error that said to escape the
  `<<`. cigen reads the step under each value the job's calls pass, so a file only a section names reruns only the
  jobs that turn the section on. `cigen validate` refuses a section it can't read (`invalid_section_tag`): one that
  isn't closed, is nested or holds a stray `<<`, one around a parameter that isn't a boolean of the command, one in a
  job's own steps, and a call that leaves out a section's parameter with no default.
