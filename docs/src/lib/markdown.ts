const TRAILING_SLASH = /\/$/;

/** The address of a page's Markdown copy: `/blog/cigen-0-2-1/` is at `/blog/cigen-0-2-1.md`. */
export function markdownPath(path: string): string {
  return path.replace(TRAILING_SLASH, ".md");
}

/** A page as plain Markdown: its title, its description as a quote, any facts, then its body. */
export function pageMarkdown(
  title: string,
  description: string,
  body: string,
  facts: string[] = []
): string {
  const meta = facts.length > 0 ? `${facts.join(" · ")}\n\n` : "";
  return `# ${title}\n\n> ${description}\n\n${meta}${body.trim()}\n`;
}

/** A list of pages as Markdown links, each with its description. */
export function listMarkdown(
  items: { title: string; path: string; description: string }[]
): string {
  return items
    .map((item) => `- [${item.title}](${item.path}): ${item.description}`)
    .join("\n");
}

export function markdownResponse(text: string): Response {
  return new Response(text, {
    headers: { "Content-Type": "text/markdown; charset=utf-8" },
  });
}
