### Skipping

- An image pinned by tag and digest (`golang:1.27-alpine@sha256:…`) is hashed by the reference as written, and no
  registry is asked. Docker pulls the digest whatever the tag says. cigen used to look the tag up and fail the hash step
  when the registry had republished it, so a routine base-image rebuild upstream broke every pipeline until someone
  edited the pin. A tag it couldn't look up ran the job every time; that job now skips.
