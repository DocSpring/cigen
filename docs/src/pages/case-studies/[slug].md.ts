import type { APIRoute, GetStaticPaths } from "astro";
import { day } from "../../lib/blog";
import {
  CASE_STUDIES_INDEX,
  type CaseStudy,
  caseStudies,
  caseStudyPath,
} from "../../lib/case-studies";
import { href } from "../../lib/docs";
import {
  listMarkdown,
  markdownPath,
  markdownResponse,
  pageMarkdown,
} from "../../lib/markdown";

// A plain-Markdown copy of every published case study, at /case-studies/<study>.md, and of the
// index at /case-studies/index.md, built, like the index page, only once a study is published.
// A commit shows as its first nine characters, as the case study page shows it.
const SHORT_COMMIT = 9;

export const getStaticPaths: GetStaticPaths = async () => {
  const studies = await caseStudies();
  if (studies.length === 0) {
    return [];
  }
  return [
    { params: { slug: "index" }, props: { studies } },
    ...studies.map((study) => ({
      params: { slug: study.id },
      props: { study },
    })),
  ];
};

function studyMarkdown({ data, body }: CaseStudy): string {
  const facts = [
    `[${data.project}](${data.repository}) at [${data.commit.slice(0, SHORT_COMMIT)}](${data.repository}/tree/${data.commit})`,
    `studied ${day(data.studied)}`,
  ];
  return pageMarkdown(data.title, data.description, body ?? "", facts);
}

function indexMarkdown(studies: CaseStudy[]): string {
  const items = studies.map((study) => ({
    title: study.data.title,
    path: href(markdownPath(caseStudyPath(study))),
    description: study.data.description,
  }));
  return pageMarkdown(
    CASE_STUDIES_INDEX.title,
    CASE_STUDIES_INDEX.description,
    listMarkdown(items)
  );
}

export const GET: APIRoute = ({ props }) => {
  const { study, studies } = props as {
    study?: CaseStudy;
    studies?: CaseStudy[];
  };
  return markdownResponse(
    study ? studyMarkdown(study) : indexMarkdown(studies ?? [])
  );
};
