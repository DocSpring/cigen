// Checks the built site (docs/dist) for what search engines and social cards need: every page has
// a unique title, a description, a canonical URL, a social card image that exists, valid JSON-LD,
// and a place in the sitemap. Run after `pnpm build`: `pnpm check:seo`.
import { readdir, readFile } from "node:fs/promises";
import { join, relative } from "node:path";
import process from "node:process";

const dist = new URL("../dist/", import.meta.url).pathname;
const site = process.env.CIGEN_SITE_URL || "https://cigen.dev";
const base = (process.env.CIGEN_SITE_BASE || "/").replace(/\/$/, "");
const origin = new URL(base || "/", site).toString().replace(/\/$/, "");

const problems = [];
const problem = (file, message) => problems.push(`${file}: ${message}`);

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

const attr = (html, pattern) => html.match(pattern)?.[1];
const meta = (html, key) =>
  attr(html, new RegExp(`<meta (?:name|property)="${key}" content="([^"]*)"`));

/** The file in dist an absolute site URL points at, or undefined if it's off-site. */
function distFile(url) {
  if (!url.startsWith(`${origin}/`)) {
    return;
  }
  const path = url.slice(origin.length);
  return join(dist, path.endsWith("/") ? `${path}index.html` : path);
}

async function exists(path) {
  try {
    await readFile(path);
    return true;
  } catch {
    return false;
  }
}

function pngSize(bytes) {
  const signature = "89504e470d0a1a0a";
  if (bytes.subarray(0, 8).toString("hex") !== signature) {
    return;
  }
  return [bytes.readUInt32BE(16), bytes.readUInt32BE(20)];
}

const files = await walk(dist);
const pages = files.filter(
  (f) => f.endsWith(".html") && !f.endsWith("404.html")
);
if (pages.length === 0) {
  problem("dist", "no HTML pages found: run `pnpm build` first");
}

const titles = new Map();
const canonicals = new Set();

for (const file of pages) {
  const name = relative(dist, file);
  const html = await readFile(file, "utf8");
  if (/<meta name="robots" content="[^"]*noindex/.test(html)) {
    continue;
  }

  const title = attr(html, /<title>([^<]*)<\/title>/);
  if (!title) {
    problem(name, "no <title>");
  } else if (titles.has(title)) {
    problem(name, `title "${title}" is also used by ${titles.get(title)}`);
  } else {
    titles.set(title, name);
  }

  const description = meta(html, "description");
  if (!description) {
    problem(name, "no meta description");
  } else if (description.length > 200) {
    problem(
      name,
      `description is ${description.length} characters; keep it under 200`
    );
  }

  const expected = `${origin}/${name.replace(/index\.html$/, "")}`;
  const canonical = attr(html, /<link rel="canonical" href="([^"]*)"/);
  if (canonical !== expected) {
    problem(name, `canonical is ${canonical}, expected ${expected}`);
  }
  canonicals.add(expected);

  for (const key of ["og:title", "og:description", "og:url", "twitter:card"]) {
    if (!meta(html, key)) {
      problem(name, `no ${key}`);
    }
  }

  const image = meta(html, "og:image");
  const imageFile = image && distFile(image);
  if (!imageFile) {
    problem(name, `og:image ${image} isn't on this site`);
  } else if (await exists(imageFile)) {
    const size = pngSize(await readFile(imageFile));
    if (!size || size[0] !== 1200 || size[1] !== 630) {
      problem(name, `og:image ${image} isn't a 1200×630 PNG`);
    }
  } else {
    problem(
      name,
      `og:image ${image} doesn't exist: add the page to cardPages() in src/lib/seo.ts`
    );
  }

  for (const [, json] of html.matchAll(
    /<script type="application\/ld\+json">([^<]*)<\/script>/g
  )) {
    try {
      const data = JSON.parse(json);
      if (data["@context"] !== "https://schema.org" || !data["@type"]) {
        problem(name, "JSON-LD without @context https://schema.org and @type");
      }
    } catch (error) {
      problem(name, `JSON-LD doesn't parse: ${error.message}`);
    }
  }
}

const sitemapIndex = join(dist, "sitemap-index.xml");
if (await exists(sitemapIndex)) {
  const sitemaps = files.filter((f) => /sitemap-\d+\.xml$/.test(f));
  const listed = new Set();
  for (const file of sitemaps) {
    for (const [, loc] of (await readFile(file, "utf8")).matchAll(
      /<loc>([^<]*)<\/loc>/g
    )) {
      listed.add(loc);
    }
  }
  for (const url of canonicals) {
    if (!listed.has(url)) {
      problem("sitemap", `${url} is missing from the sitemap`);
    }
  }
} else {
  problem("sitemap-index.xml", "missing");
}

const robots = await readFile(join(dist, "robots.txt"), "utf8").catch(() => "");
if (!robots.includes(`Sitemap: ${origin}/sitemap-index.xml`)) {
  problem(
    "robots.txt",
    `doesn't name the sitemap (${origin}/sitemap-index.xml)`
  );
}

if (problems.length > 0) {
  console.error(
    `check-seo found ${problems.length} problem(s):\n${problems.join("\n")}`
  );
  process.exit(1);
}
console.log(`check-seo: ${pages.length} pages OK`);
