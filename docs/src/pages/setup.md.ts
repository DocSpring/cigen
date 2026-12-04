import { getEntry } from "astro:content";
import type { APIRoute } from "astro";
import { docMarkdown } from "../lib/docs";

// /setup.md: the setup guide for agents as Markdown, at a short address an agent can be pointed at.
export const GET: APIRoute = async () => {
  const doc = await getEntry("docs", "setup");
  if (!doc) {
    throw new Error("src/content/docs/setup.md is missing");
  }
  return new Response(docMarkdown(doc), {
    headers: { "Content-Type": "text/markdown; charset=utf-8" },
  });
};
