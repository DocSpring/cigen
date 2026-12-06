### Install

- Each script `cigen generate` writes beside the workflows (`.github/cigen/install.sh`, `prepare.sh`, `record.sh`,
  `act-node.sh`) starts with `#!/bin/sh` and passes `shellcheck`, so a repository's shellcheck hook accepts them;
  exclude the generated files from formatters ([set up](https://cigen.dev/docs/setup/)).
