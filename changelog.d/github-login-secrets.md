### GitHub Actions

- A private image's login written as a secret (`password: ${{ secrets.REGISTRY_PASSWORD }}`) now reaches the digest
  lookup: the generated hash step passes each such expression in its `env`, as does the planner's, under a name cigen
  derives from the expression. The secret appears nowhere else in the workflow. A job whose secret isn't set still
  runs every time.
