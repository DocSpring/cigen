import { type CollectionEntry, getCollection } from "astro:content";

export type Doc = CollectionEntry<"docs">;

/** The site's base path without its trailing slash: "" on cigen.dev. */
export const BASE_PATH = import.meta.env.BASE_URL.replace(/\/$/, "");

/** The docs sidebar, in order. Every page must be listed here exactly once. */
export const sections: { title: string; pages: string[] }[] = [
  {
    title: "Start",
    pages: ["index", "install", "quick-start", "setup", "converting"],
  },
  {
    title: "Configure",
    pages: [
      "configuration",
      "jobs",
      "steps-and-commands",
      "inputs",
      "local-clone",
      "modules",
      "runner-speedups",
      "starlark",
    ],
  },
  {
    title: "Run",
    pages: ["skipping", "replay", "analyze", "providers", "cli"],
  },
  { title: "Project", pages: ["roadmap"] },
];

/** All docs pages in sidebar order. Fails the build when the sidebar and the pages disagree. */
export async function orderedDocs(): Promise<Doc[]> {
  const entries = await getCollection("docs");
  const byId = new Map(entries.map((entry) => [entry.id, entry]));
  const listed = sections.flatMap((section) => section.pages);
  const missing = listed.filter((id) => !byId.has(id));
  const unlisted = entries.filter((entry) => !listed.includes(entry.id));
  if (missing.length > 0 || unlisted.length > 0) {
    throw new Error(
      `docs sidebar (src/lib/docs.ts) and src/content/docs disagree. Listed but missing: ${missing.join(", ") || "none"}. Not listed: ${unlisted.map((e) => e.id).join(", ") || "none"}.`
    );
  }
  return listed.map((id) => byId.get(id) as Doc);
}

/** A site path with the base prefixed: `href('/docs/')`. */
export function href(path: string): string {
  return BASE_PATH + path;
}

/** The page's address under /docs/. */
export function docPath(doc: Doc): string {
  return doc.id === "index" ? "/docs/" : `/docs/${doc.id}/`;
}

/** The page as plain Markdown, for the `.md` copies and llms-full.txt. */
export function docMarkdown(doc: Doc): string {
  return `# ${doc.data.title}\n\n> ${doc.data.description}\n\n${(doc.body ?? "").trim()}\n`;
}
