/** The design's accent and its three alternates (tokens.css). */
export const accents = ["amber", "red", "blue", "green"] as const;
export type Accent = (typeof accents)[number];

/** Recolors everything accent-derived: one attribute on <html>. */
export function setAccent(accent: Accent) {
  if (accent === "amber") delete document.documentElement.dataset.accent;
  else document.documentElement.dataset.accent = accent;
}
