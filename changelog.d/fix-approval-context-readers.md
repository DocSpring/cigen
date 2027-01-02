### CircleCI

- A job with a context that has `when:` no longer breaks the plan when an approval runs after it. The plan had listed
  the approval among the jobs that read the chosen contexts, then failed because an approval has no `jobs:` entry, so
  the setup job ran the fallback config on every push. The jobs behind the approval still hash the chosen contexts.
  An approval with a context that has `when:` is now an error (#1131).
- A job whose contexts with `when:` are all trusted no longer reads the pipeline's choice of contexts, since a trusted
  context was never in its hash. Its hash changes once, so after upgrading it runs one more time, and so does every
  job that needs it. After that it skips as before (#1131).
