import { defineCollection } from "astro:content";
import { glob } from "astro/loaders";
import { z } from "astro/zod";

const docs = defineCollection({
  loader: glob({ pattern: "**/*.md", base: "./src/content/docs" }),
  schema: z.object({
    title: z.string(),
    description: z.string(),
  }),
});

/** Real projects converted to cigen. A draft is built only by the dev server, never deployed. */
const caseStudies = defineCollection({
  loader: glob({ pattern: "**/*.md", base: "./src/content/case-studies" }),
  schema: z.object({
    title: z.string(),
    description: z.string(),
    /** The project, as `owner/name`. */
    project: z.string(),
    repository: z.string().url(),
    /** The full commit the conversion was written against. */
    commit: z.string().regex(/^[0-9a-f]{40}$/),
    studied: z.coerce.date(),
    draft: z.boolean(),
  }),
});

export const collections = { docs, caseStudies };
