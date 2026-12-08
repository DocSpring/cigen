import { type CollectionEntry, getCollection } from "astro:content";

export type CaseStudy = CollectionEntry<"caseStudies">;

export const CASE_STUDIES_INDEX = {
  title: "cigen case studies",
  description:
    "Real open-source projects converted to cigen: what the conversion found, how cigen compares with the change detection they keep by hand, and how we measured it.",
};

/** Published case studies (drafts too under the dev server), newest first. */
export async function caseStudies(): Promise<CaseStudy[]> {
  const entries = await getCollection(
    "caseStudies",
    (study) => import.meta.env.DEV || !study.data.draft
  );
  return entries.sort(
    (a, b) => b.data.studied.getTime() - a.data.studied.getTime()
  );
}

export function caseStudyPath(study: CaseStudy): string {
  return `/case-studies/${study.id}/`;
}
