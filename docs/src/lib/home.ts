// Content for the homepage. The homepage's config is src/examples/home.cigen.yml, which
// tests/docs_examples.rs generates like every docs example. The modules example below is a
// design preview of a feature that isn't built, so nothing can check it yet.

import cargoToml from "../../../Cargo.toml?raw";

const VERSION_LINE = /^version\s*=\s*"([^"]+)"/m;

/** cigen's version, read from the root Cargo.toml when the site is built. */
export const cigenVersion = (() => {
  const version = VERSION_LINE.exec(cargoToml)?.[1];
  if (!version) {
    throw new Error("no version line in the root Cargo.toml");
  }
  return version;
})();

/** The prompt the homepage hands a person to paste into their coding agent. */
export function setupPrompt(setupDoc: string): string {
  return `Set up cigen in this repository. Follow ${setupDoc}`;
}

/** An example second push: one Rust file changed. */
export const run = {
  change: "src/parser.rs",
  jobs: [
    { id: "test", status: "ran", why: "src/parser.rs changed" },
    { id: "clippy", status: "ran", why: "src/parser.rs changed" },
    { id: "fmt", status: "ran", why: "src/parser.rs changed" },
    { id: "docs", status: "skipped", why: "passed at 4e1a9c0" },
    { id: "prettier", status: "skipped", why: "passed at 4e1a9c0" },
  ],
};

/** What one job's hash covers, declared and derived. */
export const hashParts = [
  {
    kind: "declared",
    item: "@rust",
    note: "src/**/*.rs, Cargo.toml, Cargo.lock",
  },
  {
    kind: "declared",
    item: "tests/**",
    note: "every tracked file under tests/",
  },
  {
    kind: "derived",
    item: "rust-toolchain.toml",
    note: "toolchain pin in the project root",
  },
  { kind: "derived", item: "scripts/check.sh", note: "a step runs it" },
  {
    kind: "derived",
    item: "commands.install_deps",
    note: "a command the job uses",
  },
  {
    kind: "derived",
    item: "job definition",
    note: "image, steps, env, provider block",
  },
  {
    kind: "derived",
    item: `cigen ${cigenVersion}`,
    note: "the version that hashes it",
  },
];

export const modulesBefore = `steps:
  - uses: actions/checkout@<sha>
  - name: Install Rust
    run: rustup toolchain install
  - uses: Swatinem/rust-cache@<sha>
  - uses: pnpm/action-setup@<sha>
  - uses: actions/setup-node@<sha>
    with:
      node-version-file: docs/.nvmrc
      cache: pnpm
      cache-dependency-path: docs/pnpm-lock.yaml
  - run: pnpm --dir docs install --frozen-lockfile
  - run: cargo clippy --all-targets -- -D warnings
  - run: pnpm --dir docs build`;

export const modulesAfter = `modules:
  - rust: { components: [clippy] }
  - node: { path: docs }
steps:
  - run: cargo clippy --all-targets -- -D warnings
  - run: pnpm --dir docs build`;

export const errorExample = `$ cigen validate
error: cigen.yml (at workflows.ci.jobs.test.requires):
unknown key \`requires\`
  help: \`requires\` is now \`needs\`.`;
