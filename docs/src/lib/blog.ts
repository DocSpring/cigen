import { type CollectionEntry, getCollection } from "astro:content";

export type Post = CollectionEntry<"blog">;

export const BLOG_INDEX = {
  title: "cigen blog",
  description:
    "Notes from building cigen: skipping CI jobs that already passed, the bugs that make skipping unsafe, and what it saves on real projects.",
};

/** Published posts (drafts too under the dev server), newest first. */
export async function posts(): Promise<Post[]> {
  const entries = await getCollection(
    "blog",
    (post) => import.meta.env.DEV || !post.data.draft
  );
  return entries.sort(
    (a, b) => b.data.published.getTime() - a.data.published.getTime()
  );
}

export function postPath(post: Post): string {
  return `/blog/${post.id}/`;
}

export function day(date: Date): string {
  return date.toISOString().slice(0, 10);
}
