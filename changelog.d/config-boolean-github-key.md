### Config

- A boolean key in a `github:` block, such as the `true:` that YAML 1.1 tools like PyYAML write for GitHub's `on:`, is
  an error (`boolean_github_key`) that names the key and says to write `on:`. Before, cigen passed the key through and
  gave the workflow its default triggers (#788).
