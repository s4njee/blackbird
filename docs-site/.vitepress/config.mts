import { readFileSync } from "node:fs";
import { defineConfig } from "vitepress";

// The site is served from GitHub Pages under the repository's path
// (https://<owner>.github.io/<repo>/); .github/workflows/docs.yml sets DOCS_BASE.
const base = process.env.DOCS_BASE ?? "/";
const repository = process.env.DOCS_REPOSITORY ?? "s4njee/blackbird";

// Colours come from the design tokens both clients use (design/tokens.json).
const tokens = JSON.parse(readFileSync(new URL("../../design/tokens.json", import.meta.url), "utf8")).colors;
const darkTokens = `
html.dark {
  --vp-c-bg: ${tokens["bg/app"]};
  --vp-c-bg-alt: ${tokens["bg/panel"]};
  --vp-c-bg-elv: ${tokens["bg/elevated"]};
  --vp-c-bg-soft: ${tokens["bg/chrome"]};
  --vp-c-divider: ${tokens["border/default"]};
  --vp-c-border: ${tokens["border/strong"]};
  --vp-c-text-1: ${tokens["text/primary"]};
  --vp-c-text-2: ${tokens["text/secondary"]};
  --vp-c-text-3: ${tokens["text/muted"]};
  --vp-c-brand-1: ${tokens["accent/text"]};
  --vp-c-brand-2: ${tokens["accent"]};
  --vp-c-brand-3: ${tokens["accent"]};
  --vp-c-brand-soft: rgba(245, 158, 11, 0.14);
  --vp-button-brand-text: ${tokens["text/on-accent"]};
  --vp-button-brand-hover-text: ${tokens["text/on-accent"]};
  --vp-button-brand-active-text: ${tokens["text/on-accent"]};
}`;

// The sidebar: every section and page of the guide (plan E37.2).
const sections = JSON.parse(readFileSync(new URL("./sidebar.json", import.meta.url), "utf8"));
const sidebar = Object.fromEntries(Object.entries(sections).map(([folder, section]) => [`/${folder}/`, [section]]));

export default defineConfig({
  title: "Blackbird",
  description: "A fast client for rtorrent: web console, desktop app and CLI.",
  base,
  lang: "en",
  cleanUrls: true,
  // Examples like http://localhost:8080 aren't links to check; every other dead link fails.
  ignoreDeadLinks: "localhostLinks",
  lastUpdated: true,
  head: [
    ["link", { rel: "icon", type: "image/jpeg", href: `${base}blackbird-icon.jpg` }],
    ["style", {}, darkTokens],
  ],
  themeConfig: {
    logo: "/blackbird-icon.jpg",
    nav: [
      { text: "Guide", link: "/guide/" },
      {
        text: "Using it",
        items: Object.entries(sections)
          .filter(([folder]) => !["guide", "reference", "developing"].includes(folder))
          .map(([folder, section]) => ({ text: section.text, link: section.items[0].link })),
      },
      { text: "Reference", link: "/reference/" },
      { text: "Developing", link: "/developing/" },
    ],
    sidebar,
    search: { provider: "local" },
    editLink: {
      pattern: `https://github.com/${repository}/edit/main/docs-site/:path`,
      text: "Edit this page on GitHub",
    },
    socialLinks: [{ icon: "github", link: `https://github.com/${repository}` }],
    footer: { message: "Blackbird is MIT-licensed. rtorrent is GPL-2.0-or-later." },
  },
});
