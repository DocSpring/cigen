import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { Resvg } from "@resvg/resvg-js";
import satori from "satori";
import type { CardPage } from "./seo";

export const CARD_WIDTH = 1200;
export const CARD_HEIGHT = 630;
const PAD_X = 72;
const PAD_Y = 64;
const HEADER_GAP = 20;

// Satori takes hex colours and TTF/OTF/WOFF fonts (not WOFF2), so the card uses the static
// Fontsource packages and these hex versions of the graphite tokens in tokens.css.
const COLORS = {
  graphite: "#161a21",
  rule: "#2b313c",
  ink: "#eceff4",
  muted: "#a4adbb",
  accent: "#7fa6ff",
  ran: "#6fd3a6",
};

const require = createRequire(import.meta.url);
const fontFile = (path: string) => readFile(require.resolve(path));

let fonts: Promise<Parameters<typeof satori>[1]["fonts"]> | undefined;
function loadFonts() {
  fonts ??= Promise.all([
    fontFile(
      "@fontsource/space-grotesk/files/space-grotesk-latin-700-normal.woff"
    ),
    fontFile("@fontsource/inter/files/inter-latin-400-normal.woff"),
    fontFile("@fontsource/inter/files/inter-latin-500-normal.woff"),
  ]).then(([display, body, bodyMedium]) => [
    { name: "Space Grotesk", data: display, weight: 700, style: "normal" },
    { name: "Inter", data: body, weight: 400, style: "normal" },
    { name: "Inter", data: bodyMedium, weight: 500, style: "normal" },
  ]);
  return fonts;
}

type Node = {
  type: string;
  props: { style?: Record<string, unknown>; children?: unknown };
};
const el = (
  type: string,
  style: Record<string, unknown>,
  children?: unknown
): Node => ({ type, props: { style, children } });

// Sizes in pixels. The mark matches favicon.svg: a filled square (a job that ran) and an
// outlined one (a job skipped).
const MARK = { filled: 22, outlined: 19, stroke: 4, gap: 10, radius: 4 };
const TITLE_SIZES = [
  { maxLength: 24, fontSize: 84 },
  { maxLength: 48, fontSize: 68 },
];
const LONG_TITLE_SIZE = 56;

function mark(): Node {
  return el("div", { display: "flex", alignItems: "center", gap: MARK.gap }, [
    el("div", {
      width: MARK.filled,
      height: MARK.filled,
      borderRadius: MARK.radius,
      backgroundColor: COLORS.ink,
    }),
    el("div", {
      width: MARK.outlined,
      height: MARK.outlined,
      borderRadius: MARK.radius,
      border: `${MARK.stroke}px solid ${COLORS.accent}`,
    }),
  ]);
}

/** Shorter titles get bigger type. */
function titleSize(title: string): number {
  return (
    TITLE_SIZES.find((size) => title.length <= size.maxLength)?.fontSize ??
    LONG_TITLE_SIZE
  );
}

/** A 1200×630 social card for a page, as SVG. */
export async function renderCardSvg(page: CardPage): Promise<string> {
  const tree = el(
    "div",
    {
      // Satori adds padding to the box's size, so the box is the canvas minus its padding.
      width: CARD_WIDTH - 2 * PAD_X,
      height: CARD_HEIGHT - 2 * PAD_Y,
      display: "flex",
      flexDirection: "column",
      justifyContent: "space-between",
      padding: `${PAD_Y}px ${PAD_X}px`,
      backgroundColor: COLORS.graphite,
      color: COLORS.ink,
      fontFamily: "Inter",
    },
    [
      el("div", { display: "flex", alignItems: "center", gap: HEADER_GAP }, [
        mark(),
        el(
          "div",
          { fontFamily: "Space Grotesk", fontSize: 40, fontWeight: 700 },
          "cigen"
        ),
        page.section
          ? el(
              "div",
              {
                marginLeft: 12,
                paddingLeft: 20,
                borderLeft: `2px solid ${COLORS.rule}`,
                fontSize: 30,
                fontWeight: 500,
                color: COLORS.accent,
              },
              page.section
            )
          : null,
      ]),
      el("div", { display: "flex", flexDirection: "column", gap: 24 }, [
        el(
          "div",
          {
            fontFamily: "Space Grotesk",
            fontWeight: 700,
            fontSize: titleSize(page.title),
            lineHeight: 1.08,
            letterSpacing: -1,
          },
          page.title
        ),
        el(
          "div",
          {
            fontSize: 30,
            lineHeight: 1.4,
            color: COLORS.muted,
            maxWidth: 1000,
          },
          page.description
        ),
      ]),
      el(
        "div",
        {
          display: "flex",
          justifyContent: "space-between",
          paddingTop: 24,
          borderTop: `1px solid ${COLORS.rule}`,
          fontSize: 26,
          color: COLORS.muted,
        },
        [
          el("div", { display: "flex" }, "CI that skips what already passed"),
          el(
            "div",
            { display: "flex", color: COLORS.ran },
            "github.com/DocSpring/cigen"
          ),
        ]
      ),
    ]
  );

  return await satori(tree as Parameters<typeof satori>[0], {
    width: CARD_WIDTH,
    height: CARD_HEIGHT,
    fonts: await loadFonts(),
  });
}

/** A 1200×630 PNG social card for a page. */
export async function renderCard(page: CardPage): Promise<Buffer> {
  const svg = await renderCardSvg(page);
  return new Resvg(svg, { fitTo: { mode: "width", value: CARD_WIDTH } })
    .render()
    .asPng();
}
