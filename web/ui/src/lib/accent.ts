import tokens from "../../../../design/tokens.json";

/** The design's accent and its three alternates (tokens.css). */
export const accents = ["amber", "red", "blue", "green"] as const;
export type Accent = (typeof accents)[number];

export const accentColors: Record<Accent, string> = {
  amber: tokens.colors.accent,
  red: tokens.colors["accent/alternate-red"],
  blue: tokens.colors["accent/alternate-blue"],
  green: tokens.colors["accent/alternate-green"],
};

export function savedAccent(value?: string): Accent {
  return accents.find((accent) => accentColors[accent] === value?.toLowerCase()) ?? "amber";
}

/** Recolors everything accent-derived: one attribute on <html>. */
export function setAccent(accent: Accent) {
  if (accent === "amber") delete document.documentElement.dataset.accent;
  else document.documentElement.dataset.accent = accent;
}
