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
  publishes it. The `/case-studies/` index is built only once a study is published, and each study gets an article card
  and JSON-LD like the other pages. `bootstrap.md` is the first, and the template for the rest: what the project's CI
  runs, the whole config, the replay estimate with its method and assumptions, what the conversion found, and what
  modules would change.
- **How a case study words its findings:**
  - A hole in a project's own CI is "proven" only when it's shown on a real commit, with a link. Otherwise say it's
    "read from their config", with the commits counted.
  - Say that a filter can't tell you what it misses, and that `cigen explain` and `cigen unclaimed` can. Never say a
    project's CI is broken.
  - Publish our own content only: no issues, pull requests or comments on the project's repositories.
  - The numbers are ours and reproducible: say what was measured (medians over N runs, a replay of N commits) and show
    or link the port.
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
  address, such as a fork's Pages site under `/<repo>/`. Write links in Markdown as `/docs/...`; the build adds the
  base.
- **Search and social cards.** `src/layouts/Base.astro` writes each page's canonical URL, Open Graph and Twitter tags
  and any JSON-LD it's given (`src/lib/seo.ts` builds SoftwareApplication, BreadcrumbList and Article objects). Every
  page gets a generated 1200×630 card at `/og/<path>.png` (`src/pages/og/`, drawn by `src/lib/og-card.ts` with
  Satori): a new kind of page must add itself to `cardPages()` in `src/lib/seo.ts`. `@astrojs/sitemap` writes
  `sitemap-index.xml`, and `/robots.txt` points at it. After `pnpm build`, `pnpm check:seo` fails when a page lacks a
  unique title, a description, a canonical URL, its card, valid JSON-LD or a place in the sitemap; the DOCS workflow
  runs it.
- **Compare pages** are Markdown in `src/content/compare/`, one per tool people use instead of cigen, served at
  `/compare/<name>/`. Each says what the tool does (from its own docs, linked), where it's the better choice, where
  cigen fits better, when to pick which, and what cigen can't do yet. `checked` is the date its claims were last
  checked against the tool's docs: recheck them, and update the date, when you edit a page. Name other tools in plain
  text, without their logos.
- **Blog posts** are Markdown in `src/content/blog/`, served at `/blog/<name>/` and listed in `/rss.xml`. A post with
  `draft: true` is built by the dev server only. Every claim must hold today (STATUS.md), and every number needs its
  source or command.
