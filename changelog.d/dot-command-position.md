### Skipping

- A trusted step that builds an image from the project root and names it with a quoted variable
  (`docker build -t "app:${TAG}" .`) no longer makes its job hash every file
  ([#925](https://github.com/DocSpring/cigen/issues/925)). cigen read the build context `.` as the `.` command. Only a
  `.` in command position sources a script now, inside a command substitution too.
