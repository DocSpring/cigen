### Config

- A `run:` or `uses:` step inside a CircleCI `when:` or `unless:` takes `trust_inputs` (#768), as a step at the top of
  a job's or a command's steps does. Each step inside is read as a step of its own, so the trust covers that step
  alone, and the key never reaches the provider. Before, the key there was refused, which left `strict_inputs: false`
  as the only way to keep such a command's jobs skipping. `trust_inputs` anywhere else inside a `when:` is still an
  error.
