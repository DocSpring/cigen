### Skipping

- A command called inside a CircleCI `when:` or `unless:` is read where it runs (#855). Before, it was read before and
  after every step, so a command that ran before a `docker pull` by an unseen reference was refused as if it ran after
  the pull.
