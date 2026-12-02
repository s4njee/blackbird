// The name search (E18.5): space-separated terms that must all match. A
// bare term is a case-insensitive substring of the precomputed lowercase
// name; label:, tag:, tracker:, path:, hash: and status: search those instead.
import type { Predicate } from "./filter";

export function searchTerms(text: string): Predicate[] {
  const tests: Predicate[] = [];
  for (const term of text.toLowerCase().split(/\s+/).filter(Boolean)) {
    const colon = term.indexOf(":");
    const prefix = colon > 0 ? term.slice(0, colon) : "";
    const value = colon > 0 ? term.slice(colon + 1) : "";
    switch (value && prefix) {
      case "label":
        tests.push((s, slot) => s.labelOf(slot).toLowerCase().includes(value));
        break;
      case "tag":
        tests.push((s, slot) => s.tagsOf(slot).some((tag) => tag.toLowerCase().includes(value)));
        break;
      case "tracker":
        tests.push((s, slot) => s.trackerOf(slot).toLowerCase().includes(value));
        break;
      case "path":
        tests.push((s, slot) => s.directoryOf(slot).toLowerCase().includes(value));
        break;
      case "hash":
        tests.push((s, slot) => s.hash[slot].toLowerCase().startsWith(value));
        break;
      case "status":
        tests.push((s, slot) => s.statusOf(slot).toLowerCase().includes(value));
        break;
      default:
        tests.push((s, slot) => s.nameLower[slot].includes(term));
    }
  }
  return tests;
}
