### Skipping

- A script or a makefile that runs content cigen can't see now makes the job's later steps run. That's a pipe into a
  shell or an interpreter (`| sh`, `| python3`, `xargs sh`), an interpreter reading computed stdin, an `eval` of
  anything but literal text, or a substitution or a variable where a command or a script goes
  (`sh "$(find tools -name 'w*')"`, `sh "$f"`). Ruby, Python, JavaScript and Perl files count their pipes into a
  shell too. Before, a program reached that way could write `$GITHUB_PATH` and the job still skipped (#994).
