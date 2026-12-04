# cigen.dev

The homepage and docs, built with [Astro](https://astro.build) into static files and deployed to GitHub Pages by the
`DOCS` workflow (`.cigen/workflows/docs/`).

```sh
pnpm --dir docs install
pnpm --dir docs dev      # http://localhost:4321
pnpm --dir docs build    # writes docs/dist
```

- **Docs pages** are plain Markdown in `src/content/docs/`. Their order and sections are in `src/lib/docs.ts`; the build
  fails if a page is missing there or listed but missing.
- **Case studies** are Markdown in `src/content/case-studies/`, one per converted project, served at
  `/case-studies/<name>/`. A study with `draft: true` is built by the dev server only, so `pnpm --dir docs build` never
  publishes it. `bootstrap.md` is the first, and the template for the rest: what the project's CI runs, the whole
  config, the replay estimate with its method and assumptions, what the conversion found, and what modules would change.
- **Every page is also served as Markdown** at `/docs/<page>.md`, and `/llms.txt`, `/llms-full.txt` and `/install.md`
  are generated from the same files (`src/pages/`).
- **`/install.sh`** is the repository's root `install.sh`, copied at build time (`src/lib/install-script.mjs`). Never add
  a second copy in `public/`.
- **YAML examples are tested.** `tests/docs_examples.rs` runs every YAML block in the docs, the case studies and the
  README through `cigen generate`. Each block's first line says what it is: `# cigen.yml`, `# .cigen/<path>`,
  `# fragment` or `# generated: <path>`. A second line `# error: <text>` means the example must fail with that text. The homepage's
  config is `src/examples/home.cigen.yml`, tested the same way.
- **The homepage** is `src/pages/index.astro`, with its content in `src/lib/home.ts`. Design tokens are in
  `src/styles/tokens.css`; colours and fonts are always referenced through them.
- **Base path.** The site defaults to `https://cigen.dev/`. `CIGEN_SITE_URL` and `CIGEN_SITE_BASE` build it for another
  address (the workflow sets them for `https://docspring.github.io/cigen/` until the domain points at Pages). Write
  links in Markdown as `/docs/...`; the build adds the base.
