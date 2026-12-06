import type { APIRoute, GetStaticPaths } from "astro";
import { day } from "../../lib/blog";
import { type Comparison, comparisons } from "../../lib/compare";
import { markdownResponse, pageMarkdown } from "../../lib/markdown";

// A plain-Markdown copy of every comparison, at /compare/<page>.md.
export const getStaticPaths: GetStaticPaths = async () =>
  (await comparisons()).map((entry) => ({
    params: { slug: entry.id },
    props: { entry },
  }));

export const GET: APIRoute = ({ props }) => {
  const { data, body } = (props as { entry: Comparison }).entry;
  const facts = [
    `Compared with [${data.alternative}](${data.alternativeUrl})`,
    `checked ${day(data.checked)}`,
  ];
  return markdownResponse(
    pageMarkdown(data.title, data.description, body ?? "", facts)
  );
};
