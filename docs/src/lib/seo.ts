import { BLOG_INDEX, postPath, posts } from "./blog";
import { CASE_STUDIES_INDEX, caseStudies, caseStudyPath } from "./case-studies";
import { COMPARE_INDEX, comparePath, comparisons } from "./compare";
import { BASE_PATH, docPath, orderedDocs } from "./docs";

export const SITE_NAME = "cigen";
export const REPO_URL = "https://github.com/DocSpring/cigen";

/** The homepage's title and description, shared by its page and its social card. */
export const HOME = {
  title: "cigen: fast CI for complex projects, from a small config",
  description:
    "cigen generates GitHub Actions and CircleCI config from a small, strict config, with modules for toolchains, caches and services, and skips jobs whose inputs already passed.",
};

/** A page that gets a generated social card at /og/<key>.png. */
export type CardPage = {
  key: string;
  /** The small label above the title: "Docs", "Compare", "Blog". */
  section: string;
  title: string;
  description: string;
};

/**
 * The card key for a page path: "/" is "index", "/docs/skipping/" is "docs/skipping".
 * The path may carry the site's base ("/cigen/docs/").
 */
export function cardKey(pathname: string): string {
  const withoutBase =
    BASE_PATH && pathname.startsWith(BASE_PATH)
      ? pathname.slice(BASE_PATH.length)
      : pathname;
  const key = withoutBase.replace(/^\/+|\/+$/g, "");
  return key === "" ? "index" : key;
}

/** Every page with a social card. A page missing here gets no card, and check-seo fails the build. */
export async function cardPages(): Promise<CardPage[]> {
  const docs = await orderedDocs();
  const compared = await comparisons();
  const studies = await caseStudies();
  const blogPosts = await posts();
  return [
    { key: "index", section: "", ...HOME },
    ...docs.map((doc) => ({
      key: cardKey(docPath(doc)),
      section: "Docs",
      title: doc.id === "index" ? "cigen docs" : doc.data.title,
      description: doc.data.description,
    })),
    { key: "compare", section: "Compare", ...COMPARE_INDEX },
    ...compared.map((entry) => ({
      key: cardKey(comparePath(entry)),
      section: "Compare",
      title: entry.data.title,
      description: entry.data.description,
    })),
    ...(studies.length > 0
      ? [
          {
            key: "case-studies",
            section: "Case studies",
            ...CASE_STUDIES_INDEX,
          },
        ]
      : []),
    ...studies.map((study) => ({
      key: cardKey(caseStudyPath(study)),
      section: "Case study",
      title: study.data.title,
      description: study.data.description,
    })),
    { key: "blog", section: "Blog", ...BLOG_INDEX },
    ...blogPosts.map((post) => ({
      key: cardKey(postPath(post)),
      section: "Blog",
      title: post.data.title,
      description: post.data.description,
    })),
  ];
}

/** An absolute URL for a site path ("/docs/"), with the base added. */
export function siteUrl(site: URL | undefined, path: string): string {
  return new URL(BASE_PATH + path, site ?? "https://cigen.dev").toString();
}

type JsonLd = Record<string, unknown>;

/** schema.org SoftwareApplication for the homepage. Claims only what STATUS.md says works. */
export function softwareApplication(site: URL | undefined): JsonLd {
  return {
    "@context": "https://schema.org",
    "@type": "SoftwareApplication",
    name: SITE_NAME,
    description: HOME.description,
    url: siteUrl(site, "/"),
    applicationCategory: "DeveloperApplication",
    operatingSystem: "macOS, Linux",
    license: "https://opensource.org/licenses/MIT",
    isAccessibleForFree: true,
    offers: { "@type": "Offer", price: "0", priceCurrency: "USD" },
    codeRepository: REPO_URL,
    sameAs: [REPO_URL],
  };
}

/** schema.org WebSite, so search engines know the site's name. */
export function webSite(site: URL | undefined): JsonLd {
  return {
    "@context": "https://schema.org",
    "@type": "WebSite",
    name: SITE_NAME,
    url: siteUrl(site, "/"),
  };
}

/** schema.org BreadcrumbList from (name, site path) pairs, home first. */
export function breadcrumbs(
  site: URL | undefined,
  trail: { name: string; path: string }[]
): JsonLd {
  return {
    "@context": "https://schema.org",
    "@type": "BreadcrumbList",
    itemListElement: trail.map((crumb, index) => ({
      "@type": "ListItem",
      position: index + 1,
      name: crumb.name,
      item: siteUrl(site, crumb.path),
    })),
  };
}

/** schema.org Article (blog posts, case studies, compare pages). */
export function article(
  site: URL | undefined,
  page: {
    title: string;
    description: string;
    path: string;
    published: Date;
    updated?: Date;
  }
): JsonLd {
  return {
    "@context": "https://schema.org",
    "@type": "Article",
    headline: page.title,
    description: page.description,
    url: siteUrl(site, page.path),
    mainEntityOfPage: siteUrl(site, page.path),
    image: siteUrl(site, `/og/${cardKey(page.path)}.png`),
    datePublished: page.published.toISOString(),
    dateModified: (page.updated ?? page.published).toISOString(),
    author: { "@type": "Organization", name: "DocSpring", url: REPO_URL },
    publisher: { "@type": "Organization", name: "DocSpring" },
  };
}

/** JSON for a <script type="application/ld+json">, safe inside HTML. */
export function jsonLdScript(data: JsonLd): string {
  return JSON.stringify(data).replace(/</g, "\\u003c");
}
