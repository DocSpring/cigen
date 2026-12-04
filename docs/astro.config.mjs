// @ts-check
import process from "node:process";
import { satteri } from "@astrojs/markdown-satteri";
import sitemap from "@astrojs/sitemap";
import { defineConfig } from "astro/config";
import { baseLinks } from "./src/lib/base-links.mjs";
import { installScript } from "./src/lib/install-script.mjs";

// The site is served from https://cigen.dev/. Until that domain points at GitHub Pages, the
// docs workflow builds it for https://docspring.github.io/cigen/ by setting both variables.
const site = process.env.CIGEN_SITE_URL || "https://cigen.dev";
const base = process.env.CIGEN_SITE_BASE || "/";

export default defineConfig({
  site,
  base,
  trailingSlash: "ignore",
  integrations: [
    installScript(new URL("../install.sh", import.meta.url)),
    sitemap(),
  ],
  build: { format: "directory" },
  markdown: {
    shikiConfig: { theme: "github-dark-dimmed" },
    processor: satteri({ mdastPlugins: [baseLinks(base)] }),
  },
});
