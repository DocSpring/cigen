// Checks the built site (docs/dist): every HTML page links to a plain-Markdown copy of itself
// (`<link rel="alternate" type="text/markdown">`), and that copy was built, as agents are told
// ("every page is also served as Markdown"). Run after `pnpm build`: `pnpm check:markdown`.
import { access, readdir, readFile } from "node:fs/promises";
import { join, relative } from "node:path";
import process from "node:process";

const dist = new URL("../dist/", import.meta.url).pathname;
const base = (process.env.CIGEN_SITE_BASE || "/").replace(/\/$/, "");
const ALTERNATE = /<link rel="alternate" type="text\/markdown" href="([^"]+)"/;
// Pages that aren't content: the not-found page.
const EXEMPT = new Set(["404.html"]);

async function walk(dir) {
  const entries = await readdir(dir, { withFileTypes: true });
  const files = await Promise.all(
    entries.map((entry) => {
      const path = join(dir, entry.name);
      return entry.isDirectory() ? walk(path) : [path];
    })
  );
  return files.flat();
}

async function exists(path) {
  try {
    await access(path);
    return true;
  } catch {
    return false;
  }
}

const pages = (await walk(dist)).filter((file) => file.endsWith(".html"));
const problems = [];
for (const page of pages) {
  const name = relative(dist, page);
  if (EXEMPT.has(name)) {
    continue;
  }
  const href = (await readFile(page, "utf8")).match(ALTERNATE)?.[1];
  if (!href) {
    problems.push(`${name}: no <link rel="alternate" type="text/markdown">`);
    continue;
  }
  const path = href.startsWith(base) ? href.slice(base.length) : href;
  if (!(path.startsWith("/") && (await exists(join(dist, path))))) {
    problems.push(`${name}: its Markdown copy ${href} wasn't built`);
  }
}

if (problems.length > 0) {
  console.error(
    `${problems.length} of ${pages.length} pages have no Markdown copy:`
  );
  for (const line of problems) {
    console.error(`  ${line}`);
  }
  process.exit(1);
}
console.log(`check-markdown: ${pages.length} pages OK`);
