### Upgrading

- An image pinned by tag and digest (`app:1.4@sha256:…`) now has its tag looked up too. When the tag points to another
  digest, the hash step fails and names both: update the pin. When cigen can't look the tag up (a private image it has
  no login for, no network), the job runs every time instead of skipping on a pin nobody checked. Give the image its
  login, or pin the digest alone (`app@sha256:…`), to let such a job skip again.

### Skipping

- A private image's digest is looked up with the login the job pulls it with: its `credentials` (CircleCI's `auth`),
  with `$NAME`, `${NAME}` and GitHub's `${{ env.NAME }}` read from the hash step's environment. An image with no login
  of its own takes Docker's, from `config.json` or its credential helper. A login is never printed. A login the hash
  step can't read, such as `${{ secrets.NAME }}`, runs the job every time with a warning that says why.
