import type { APIRoute, GetStaticPaths } from "astro";
import { type Doc, docMarkdown, orderedDocs } from "../../lib/docs";

// A plain-Markdown copy of every docs page, at /docs/<page>.md (the overview is /docs/index.md).
export const getStaticPaths: GetStaticPaths = async () => {
  const docs = await orderedDocs();
  return docs.map((doc) => ({ params: { slug: doc.id }, props: { doc } }));
};

export const GET: APIRoute = ({ props }) =>
  new Response(docMarkdown((props as { doc: Doc }).doc), {
    headers: { "Content-Type": "text/markdown; charset=utf-8" },
  });
