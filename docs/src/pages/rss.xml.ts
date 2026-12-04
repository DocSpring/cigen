import rss from "@astrojs/rss";
import type { APIRoute } from "astro";
import { BLOG_INDEX, postPath, posts } from "../lib/blog";
import { siteUrl } from "../lib/seo";

export const GET: APIRoute = async ({ site }) =>
  rss({
    title: BLOG_INDEX.title,
    description: BLOG_INDEX.description,
    site: siteUrl(site, "/"),
    items: (await posts()).map((post) => ({
      title: post.data.title,
      description: post.data.description,
      pubDate: post.data.published,
      link: siteUrl(site, postPath(post)),
    })),
  });
