### Config

- Build jobs in two workflows may push the same image when they're the same build: the same job in all but its id and
  workflow, needing the same jobs in turn. A second workflow can then run its jobs in an image the first one builds,
  with build jobs of its own. Any difference between the two is still an error (#868).
