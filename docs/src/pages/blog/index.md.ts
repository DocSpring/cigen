import type { APIRoute } from "astro";
import { BLOG_INDEX, postPath, posts } from "../../lib/blog";
import { href } from "../../lib/docs";
import {
  listMarkdown,
  markdownPath,
  markdownResponse,
  pageMarkdown,
} from "../../lib/markdown";

// /blog/index.md: the blog's posts, newest first, each linking to its Markdown copy.
export const GET: APIRoute = async () => {
  const items = (await posts()).map((post) => ({
    title: post.data.title,
    path: href(markdownPath(postPath(post))),
    description: post.data.description,
  }));
  return markdownResponse(
    pageMarkdown("Blog", BLOG_INDEX.description, listMarkdown(items))
  );
};
