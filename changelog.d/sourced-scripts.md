### Skipping

- A step that sources a committed script by a literal path before it runs anything else, as in `source tools/env`, is
  now read with the script's text in place of that line (#604). The strict reader judges the text as it judges the
  step's own: a `cd` in the script moves the commands after it, and anything cigen refuses in a step is refused there.
  The script is an input too. Before, only a script of literal exports was read, and any other made the step refused.
  A script that holds `return`, sources another script or runs `eval` is still refused. So is one that isn't
  complete on its own, such as a last line ending in `\` or an `if` it doesn't close. A trusted or set-aside
  step that sources such a script still hashes every file.
