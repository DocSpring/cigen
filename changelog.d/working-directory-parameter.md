### Skipping

- A step's `working-directory`, or an action's `working_directory` input, that holds a command's parameter
  (`<< parameters.dir >>`) is placed with each value the calls pass, and the step is read from each directory (#695).
  Before, the template itself was taken as the directory, which cigen can't place, and the job never skipped. Immich's
  CI passes its mise action a directory this way.
