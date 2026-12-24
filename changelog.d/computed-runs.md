### Skipping

- A script or a makefile that runs content cigen can't see now makes the job's later steps run: a pipe into a shell
  (`| sh`, `xargs sh`), an `eval` of anything but literal text, or a command substitution where a command or a script
  goes (`sh "$(find tools -name 'w*')"`). Before, a program reached that way could write `$GITHUB_PATH` and the job
  still skipped (#994).
