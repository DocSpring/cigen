import { type CollectionEntry, getCollection } from "astro:content";

export type Comparison = CollectionEntry<"compare">;

export const COMPARE_INDEX = {
  title: "Compare cigen",
  description:
    "How cigen differs from path filters, changed-file actions, build-system caches and CI providers' own features: where each is better, and when to pick which.",
};

/** Every comparison, sorted by title. */
export async function comparisons(): Promise<Comparison[]> {
  const entries = await getCollection("compare");
  return entries.sort((a, b) => a.data.title.localeCompare(b.data.title));
}

export function comparePath(entry: Comparison): string {
  return `/compare/${entry.id}/`;
}
