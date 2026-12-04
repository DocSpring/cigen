// Prefixes root-relative Markdown links (`/docs/install/`) with the site's base path, so the
// same Markdown works on cigen.dev and under a sub-path. The raw `.md` copies keep the
// original links. A Sätteri mdast plugin: a visitor returns the node that replaces the one it
// was given.
const TRAILING_SLASH = /\/$/;

export function baseLinks(base = "/") {
  const prefix = base.replace(TRAILING_SLASH, "");
  const rewrite = (node) =>
    prefix && node.url.startsWith("/") && !node.url.startsWith("//")
      ? { ...node, url: prefix + node.url }
      : undefined;
  return { name: "cigen-base-links", link: rewrite, definition: rewrite };
}
