import { type CollectionEntry, getCollection } from "astro:content";

export type CaseStudy = CollectionEntry<"caseStudies">;

export const CASE_STUDIES_INDEX = {
  title: "cigen case studies",
  description:
    "Real open source projects converted to cigen in our own forks, with an estimate of how many CI job runs cigen would have skipped, how it was measured, and what the conversion found.",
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
