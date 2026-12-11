### Commands

- `cigen validate` warns once for the files a job derives that one exclude covers, naming the first two and counting the
  rest, instead of once per file. A project with a workspace's `package.json` under an exclude got hundreds of lines.
