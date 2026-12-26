### GitHub Actions

- A cigen `matrix:` instance folds a condition that's constant once its value is filled in. A step with
  `if: ${{ matrix.tls == 'aws-lc' }}` used to read `${{ 'aws-lc' == 'aws-lc' }}` in one instance, which actionlint
  rejects. Now that step loses its `if:` there, and in an instance where the condition is always false the step is left
  out. Only literals and `==`, `!=`, `!`, `&&`, `||` fold; anything that reads a context stays as written.
