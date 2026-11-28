/** The design's accent and its three alternates (tokens.css). */
export const accents = ["amber", "red", "blue", "green"] as const;
export type Accent = (typeof accents)[number];

export const accentColors: Record<Accent, string> = {
  amber: "#f59e0b", red: "#e5484d", blue: "#2f9dff", green: "#3fb950",
};

export function savedAccent(value?: string): Accent {
  return accents.find((accent) => accentColors[accent] === value?.toLowerCase()) ?? "amber";
}

/** Recolors everything accent-derived: one attribute on <html>. */
export function setAccent(accent: Accent) {
  if (accent === "amber") delete document.documentElement.dataset.accent;
  else document.documentElement.dataset.accent = accent;
}
