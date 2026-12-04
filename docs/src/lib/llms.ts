import { BASE_PATH, docMarkdown, orderedDocs, sections } from "./docs";

const SUMMARY =
  "cigen compiles one strict CI config (cigen.yml, or the same document split under .cigen/) into native GitHub Actions workflows and CircleCI config, and skips jobs whose inputs already passed.";

/** An absolute URL on the site, for files agents fetch. */
export function absolute(site: URL | undefined, path: string): string {
  return new URL(BASE_PATH + path, site ?? "https://cigen.dev").toString();
}

/** /llms.txt: what cigen is and a link to the Markdown copy of every page. */
export async function llmsIndex(site: URL | undefined): Promise<string> {
  const docs = await orderedDocs();
  const byId = new Map(docs.map((doc) => [doc.id, doc]));
  const lines = [
    "# cigen",
    "",
    `> ${SUMMARY}`,
    "",
    "cigen is being rebuilt as an agent-first tool. The docs describe what exists today and mark what is planned. Install it with `curl -fsSL https://cigen.dev/install.sh | sh`; every page below is plain Markdown.",
    "",
  ];
  for (const section of sections) {
    lines.push(`## ${section.title}`, "");
    for (const id of section.pages) {
      const doc = byId.get(id);
      if (doc) {
        lines.push(
          `- [${doc.data.title}](${absolute(site, `/docs/${id}.md`)}): ${doc.data.description}`
        );
      }
    }
    lines.push("");
  }
  lines.push(
    "## Optional",
    "",
    `- [All docs in one file](${absolute(site, "/llms-full.txt")})`,
    `- [Install instructions for agents](${absolute(site, "/install.md")})`,
    "- [Source code](https://github.com/DocSpring/cigen)",
    ""
  );
  return lines.join("\n");
}

/** /llms-full.txt: every page's Markdown, in sidebar order. */
export async function llmsFull(): Promise<string> {
  const docs = await orderedDocs();
  return [
    `# cigen documentation\n\n> ${SUMMARY}\n`,
    ...docs.map(docMarkdown),
  ].join("\n---\n\n");
}
