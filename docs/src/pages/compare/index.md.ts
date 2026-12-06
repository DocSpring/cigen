import type { APIRoute } from "astro";
import { COMPARE_INDEX, comparePath, comparisons } from "../../lib/compare";
import { href } from "../../lib/docs";
import {
  listMarkdown,
  markdownPath,
  markdownResponse,
  pageMarkdown,
} from "../../lib/markdown";

// /compare/index.md: every comparison, each linking to its Markdown copy.
export const GET: APIRoute = async () => {
  const items = (await comparisons()).map((entry) => ({
    title: entry.data.title,
    path: href(markdownPath(comparePath(entry))),
    description: entry.data.description,
  }));
  return markdownResponse(
    pageMarkdown(
      COMPARE_INDEX.title,
      COMPARE_INDEX.description,
      listMarkdown(items)
    )
  );
};
