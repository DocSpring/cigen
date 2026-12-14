### Config

- A step cigen passes to the provider as written (a command call, a `when:`, a `uses:` step's inputs) keeps the final
  newline of a block scalar (`|`) at its end (#772). Before, the value reached the generated config one character
  short, which changed a here-doc body or file contents passed as a parameter.
