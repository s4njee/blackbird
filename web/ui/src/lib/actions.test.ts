import { afterEach, describe, expect, test, vi } from "vitest";
import type { Delta } from "./live/protocol";
import { columnNames } from "./live/store";
import { randomStore } from "./live/fixture";

const reply = vi.hoisted(() => ({ next: null as null | (() => Promise<unknown>) }));
vi.mock("./api", async (original) => ({
  ...(await original<typeof import("./api")>()),
  api: vi.fn(() => reply.next!()),
}));

const { live } = await import("./app");
const { act, confirmWithin, expectedStatus } = await import("./actions");

function load() {
  return randomStore(120, 9, live.store);
}

function pausedSlot() {
  const store = live.store;
  for (const slot of store.slots()) if (store.statusOf(slot) === "Paused" && store.completed[slot] < store.size[slot]) return slot;
  throw new Error("no paused row");
}

const empty = { labels: [], trackers: [], directories: [], messages: [], tags: [] };

afterEach(() => vi.useRealTimers());

describe("optimistic actions (E19.1, WNFR-10)", () => {
  test("expected statuses", () => {
    expect(expectedStatus("start", "Paused", false)).toBe("Downloading");
    expect(expectedStatus("start", "Completed", true)).toBe("Seeding");
    expect(expectedStatus("start", "Seeding", true)).toBeNull();
    expect(expectedStatus("stop", "Seeding", true)).toBe("Completed");
    expect(expectedStatus("stop", "Downloading", false)).toBe("Paused");
    expect(expectedStatus("pause", "Downloading", false)).toBe("Paused");
    expect(expectedStatus("recheck", "Seeding", true)).toBe("Checking");
    expect(expectedStatus("reannounce", "Seeding", true)).toBeNull();
  });

  test("a row changes at once and reverts when rtorrent refuses", async () => {
    const store = load();
    const slot = pausedSlot();
    const hash = store.hash[slot];
    reply.next = () => Promise.resolve({ ok: [], failed: [{ hash, fault: "Could not find info-hash." }] });
    const done = act("start", {}, { hashes: [hash] });
    expect(store.statusOf(slot)).toBe("Downloading");
    await done;
    expect(store.statusOf(slot)).toBe("Paused");
  });

  test("a network failure reverts every row", async () => {
    const store = load();
    const slot = pausedSlot();
    reply.next = () => Promise.reject(new TypeError("fetch failed"));
    await act("start", {}, { hashes: [store.hash[slot]] });
    expect(store.statusOf(slot)).toBe("Paused");
  });

  test("the server's delta confirms; silence reverts", async () => {
    vi.useFakeTimers();
    const store = load();
    const slots = [...store.slots()].filter((s) => store.statusOf(s) === "Paused" && store.completed[s] < store.size[s]);
    expect(slots.length).toBeGreaterThan(1);
    const [confirmed, silent] = slots;
    reply.next = () => Promise.resolve({ ok: [store.hash[confirmed], store.hash[silent]], failed: [] });
    await act("start", {}, { hashes: [store.hash[confirmed], store.hash[silent]] });
    const status = columnNames.indexOf("status");
    store.delta({ t: "delta", seq: store.seq + 1, added: { ids: [], cols: columnNames.map(() => []) }, removed: [],
      changed: [[store.slotId[confirmed], status, "Downloading"]], dict: empty,
      dictBase: { labels: store.dict.labels.length, trackers: store.dict.trackers.length, directories: store.dict.directories.length, messages: store.dict.messages.length, tags: store.dict.tags.length } } as Delta);
    vi.advanceTimersByTime(confirmWithin + 1);
    expect(store.statusOf(confirmed)).toBe("Downloading");
    expect(store.statusOf(silent)).toBe("Paused");
  });

  test("labels known to the store and priorities patch too", async () => {
    const store = load();
    const slot = [...store.slots()][0];
    reply.next = () => Promise.resolve({ ok: [store.hash[slot]], failed: [] });
    const pending = act("set_label", { label: "kernel" }, { hashes: [store.hash[slot]] });
    expect(store.labelOf(slot)).toBe("kernel");
    await pending;
    await act("set_priority", { priority: 0 }, { hashes: [store.hash[slot]] });
    expect(store.priority[slot]).toBe(0);
  });
});
