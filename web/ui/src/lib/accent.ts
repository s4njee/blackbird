import tokens from "../../../../design/tokens.json";

/** Blackbird indigo, the console's default, and the alternates (base.css). */
export const accents = ["indigo", "amber", "red", "blue", "green"] as const;
export type Accent = (typeof accents)[number];

export const accentColors: Record<Accent, string> = {
  indigo: tokens.colors["accent/alternate-indigo"],
  amber: tokens.colors["accent/alternate-amber"],
  red: tokens.colors["accent/alternate-red"],
  blue: tokens.colors["accent/alternate-blue"],
  green: tokens.colors["accent/alternate-green"],
};

export function savedAccent(value?: string): Accent {
  return accents.find((accent) => accentColors[accent] === value?.toLowerCase()) ?? "indigo";
}

/** Recolors everything accent-derived: one attribute on <html>. */
export function setAccent(accent: Accent) {
  if (accent === "indigo") delete document.documentElement.dataset.accent;
  else document.documentElement.dataset.accent = accent;
}
