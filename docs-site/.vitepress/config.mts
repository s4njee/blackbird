import { existsSync, readFileSync } from "node:fs";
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
  --vp-c-brand-soft: rgba(250, 250, 250, 0.14);
  --vp-button-brand-text: ${tokens["text/on-accent"]};
  --vp-button-brand-hover-text: ${tokens["text/on-accent"]};
  --vp-button-brand-active-text: ${tokens["text/on-accent"]};
}`;

// The sidebar: every section and page of the guide (plan E37.2).
const sections = JSON.parse(readFileSync(new URL("./sidebar.json", import.meta.url), "utf8"));
const sidebar = Object.fromEntries(Object.entries(sections).map(([folder, section]) => [`/${folder}/`, [section]]));

// Pictures of Blackbird are live screenshots (plan E38.1), taken by `pnpm -C web/ui shots`
// into public/shots/. A page naming one that doesn't exist fails the build.
const shotsDir = new URL("../public/shots/", import.meta.url);
function checkShots(md: any) {
  const image = md.renderer.rules.image;
  md.renderer.rules.image = (tokens: any, idx: number, options: any, env: any, self: any) => {
    const src: string = tokens[idx].attrGet("src") ?? "";
    const match = src.match(/^\/shots\/([\w-]+\.png)$/);
    if (match && !existsSync(new URL(match[1], shotsDir))) {
      throw new Error(`${env.relativePath}: no screenshot ${src}; add the scene to web/ui/e2e/docs and run pnpm -C web/ui shots`);
    }
    return image(tokens, idx, options, env, self);
  };
}

export default defineConfig({
  title: "Blackbird",
  description: "A fast client for rtorrent: web console, desktop app and CLI.",
  base,
  lang: "en",
  cleanUrls: true,
  // Examples like http://localhost:8080 aren't links to check; every other dead link fails.
  ignoreDeadLinks: "localhostLinks",
  lastUpdated: true,
  markdown: { config: checkShots },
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
      { text: "Changelog", link: "/changelog" },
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
