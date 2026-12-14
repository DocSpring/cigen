### Config

- `cigen validate` and `cigen generate` refuse a step that calls a command no one defines (`unknown_command`, #763).
  The error names the command, the job or command whose step calls it, and the file. Before, `validate` passed such a
  config, and `generate` failed inside the CircleCI provider with CircleCI's own message and no file. CircleCI's own
  steps, orb commands (`orb/command`) and names a parameter fills in aren't looked up, and the steps inside a `when:` or
  `unless:` are checked too. A call
  to a command that fails to parse isn't reported too: the command's own error is the one to fix (#767).
