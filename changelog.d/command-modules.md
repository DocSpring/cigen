### Config

- A command's steps can hold `- modules:` (#436): cigen puts the command's steps into each job that uses it, its
  parameters filled in, with that job's modules where the marker is, rather than rendering it as a CircleCI command. A
  shared "delete, install, build" setup is one step in each job instead of three.
