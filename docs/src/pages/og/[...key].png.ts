import type { APIRoute, GetStaticPaths } from "astro";
import { renderCard } from "../../lib/og-card";
import { type CardPage, cardPages } from "../../lib/seo";

export const getStaticPaths: GetStaticPaths = async () =>
  (await cardPages()).map((page) => ({
    params: { key: page.key },
    props: { page },
  }));

export const GET: APIRoute<{ page: CardPage }> = async ({ props }) =>
  new Response(new Uint8Array(await renderCard(props.page)), {
    headers: { "Content-Type": "image/png" },
  });
