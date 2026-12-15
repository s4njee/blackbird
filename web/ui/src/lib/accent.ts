import tokens from "../../../../design/tokens.json";

/** The reference dark theme's white accent, and the alternatives (base.css). */
export const accents = ["white", "indigo", "amber", "red", "blue", "green"] as const;
export type Accent = (typeof accents)[number];

export const accentColors: Record<Accent, string> = {
  white: tokens.colors["accent"],
  indigo: tokens.colors["accent/alternate-indigo"],
  amber: tokens.colors["accent/alternate-amber"],
  red: tokens.colors["accent/alternate-red"],
  blue: tokens.colors["accent/alternate-blue"],
  green: tokens.colors["accent/alternate-green"],
};

export function savedAccent(value?: string): Accent {
  return accents.find((accent) => accentColors[accent] === value?.toLowerCase()) ?? "white";
}

/** Recolors everything accent-derived: one attribute on <html>. */
export function setAccent(accent: Accent) {
  if (accent === "white") delete document.documentElement.dataset.accent;
  else document.documentElement.dataset.accent = accent;
}
