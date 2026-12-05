import type { APIRoute, GetStaticPaths } from "astro";
import { day, type Post, posts } from "../../lib/blog";
import { markdownResponse, pageMarkdown } from "../../lib/markdown";

// A plain-Markdown copy of every post, at /blog/<post>.md.
export const getStaticPaths: GetStaticPaths = async () =>
  (await posts()).map((post) => ({
    params: { slug: post.id },
    props: { post },
  }));

export const GET: APIRoute = ({ props }) => {
  const { data, body } = (props as { post: Post }).post;
  const facts = [`Published ${day(data.published)}`];
  if (data.updated) {
    facts.push(`updated ${day(data.updated)}`);
  }
  return markdownResponse(
    pageMarkdown(data.title, data.description, body ?? "", facts)
  );
};
