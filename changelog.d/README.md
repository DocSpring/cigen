# Changelog fragments

Unreleased changes are listed here, one file per change, and never under an `## Unreleased` heading in
[CHANGELOG.md](../CHANGELOG.md): pull requests that each added lines to the same section conflicted with each other.

A pull request that changes behaviour adds one file named after its branch or topic, such as
`changelog.d/kache-s3-remote.md`. The file holds one or more `### <section>` headings, each followed by its entries:

```markdown
### Skipping

- A job whose inputs are only a submodule reruns when the submodule's pinned commit changes.
```

- The sections, in the order a release lists them: Upgrading, Skipping, Install, Commands, Config, GitHub Actions,
  CircleCI, Known limits, Docs.
- An entry starts with `- `, and its continuation lines are indented by two spaces. Nothing goes before the first
  heading, and no other headings go in the file.

`sh scripts/changelog check` checks the fragments and refuses an `## Unreleased` section in CHANGELOG.md; CI's `lint`
job runs it. `sh scripts/changelog preview` prints the next release's section. At a release,
`sh scripts/changelog assemble X.Y.Z` writes that section into CHANGELOG.md as `## X.Y.Z`, above the last release, and
deletes the fragments. It leaves the earlier releases unchanged, and refuses to write if they would change.
