import type { APIRoute } from "astro";
import { llmsIndex } from "../lib/llms";
import { markdownResponse } from "../lib/markdown";

// /index.md: the home page as Markdown, which is the site's index for agents, as /llms.txt is.
export const GET: APIRoute = async ({ site }) =>
  markdownResponse(await llmsIndex(site));
