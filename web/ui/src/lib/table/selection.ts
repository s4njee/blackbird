// Which torrents are selected, held by hash so it survives sorting,
// filtering and refreshes (E17.5). "Select all shown" with more than 1,000
// rows is kept as the filter plus exceptions, so actions can send a
// selector instead of every hash.
import { createSignal, type Accessor, type Setter } from "solid-js";
import type { Filter, Targets } from "../live/protocol";
import { compile, type Predicate } from "./filter";
import type { TorrentView } from "./view";

export const selectorThreshold = 1000;

interface AllShown {
  filter: Filter;
  predicate: Predicate;
  except: Set<string>;
}

export class Selection {
  readonly version: Accessor<number>;
  /** The torrent the detail panel shows: the most recently clicked. */
  readonly focused: Accessor<string | null>;
  private setVersion: Setter<number>;
  private setFocused: Setter<string | null>;
  private hashes = new Set<string>();
  private all: AllShown | null = null;
  private anchor: string | null = null;
  /** The keyboard cursor; usually the focused row. */
  cursor: string | null = null;

  constructor(private view: TorrentView) {
    [this.version, this.setVersion] = createSignal(0, { ownedWrite: true });
    [this.focused, this.setFocused] = createSignal<string | null>(null, { ownedWrite: true });
  }

  private changed() {
    this.setVersion((v) => v + 1);
  }

  isSelected(slot: number): boolean {
    const store = this.view.store;
    const hash = store.hash[slot];
    if (this.all) return store.slotId[slot] >= 0 && this.all.predicate(store, slot) && !this.all.except.has(hash);
    return this.hashes.has(hash);
  }

  /** Selected rows among those shown. */
  count(): number {
    if (!this.all) {
      let n = 0;
      for (const hash of this.hashes) if (this.view.store.slotOf(hash) !== undefined) n++;
      return n;
    }
    let n = 0;
    for (const slot of this.view.store.slots()) if (this.isSelected(slot)) n++;
    return n;
  }

  /** Selected hashes that still exist (all of them, even in selector mode). */
  selectedHashes(): string[] {
    if (!this.all) return [...this.hashes].filter((h) => this.view.store.slotOf(h) !== undefined);
    const out: string[] = [];
    for (const slot of this.view.store.slots()) if (this.isSelected(slot)) out.push(this.view.store.hash[slot]);
    return out;
  }

  /** What an action applies to. */
  targets(): Targets | null {
    if (this.all) return { selector: { filter: this.all.filter, except: [...this.all.except] } };
    const hashes = this.selectedHashes();
    return hashes.length ? { hashes: hashes as [string, ...string[]] } : null;
  }

  isEmpty(): boolean {
    return this.all ? false : this.selectedHashes().length === 0;
  }

  private materialise() {
    if (!this.all) return;
    this.hashes = new Set(this.selectedHashes());
    this.all = null;
  }

  /** A click: alone, ⌘/Ctrl to toggle, ⇧ for a range from the anchor. */
  click(hash: string, mods: { toggle?: boolean; range?: boolean } = {}) {
    const store = this.view.store;
    if (mods.range && this.anchor) {
      const from = this.view.indexOf(store.slotOf(this.anchor) ?? -1);
      const to = this.view.indexOf(store.slotOf(hash) ?? -1);
      if (from >= 0 && to >= 0) {
        if (!mods.toggle) {
          this.all = null;
          this.hashes.clear();
        } else this.materialise();
        const [lo, hi] = from < to ? [from, to] : [to, from];
        for (let i = lo; i <= hi; i++) this.hashes.add(store.hash[this.view.order[i]]);
        this.cursor = hash;
        this.setFocused(hash);
        this.changed();
        return;
      }
    }
    if (mods.toggle) {
      if (this.all) {
        if (this.all.except.has(hash)) this.all.except.delete(hash);
        else this.all.except.add(hash);
      } else if (this.hashes.has(hash)) this.hashes.delete(hash);
      else this.hashes.add(hash);
    } else {
      this.all = null;
      this.hashes = new Set([hash]);
    }
    this.anchor = this.cursor = hash;
    this.setFocused(hash);
    this.changed();
  }

  /** Right-click: keep the selection if the row is in it, otherwise select just the row. */
  contextClick(hash: string) {
    const slot = this.view.store.slotOf(hash);
    if (slot !== undefined && this.isSelected(slot)) {
      this.setFocused(hash);
      return;
    }
    this.click(hash);
  }

  selectAll() {
    const view = this.view;
    if (view.length > selectorThreshold) {
      const filter = view.state.filter;
      this.all = { filter, predicate: compile(filter), except: new Set() };
      this.hashes.clear();
    } else {
      this.all = null;
      this.hashes = new Set();
      for (let i = 0; i < view.length; i++) this.hashes.add(view.store.hash[view.order[i]]);
    }
    this.changed();
  }

  clear() {
    this.all = null;
    this.hashes.clear();
    this.anchor = null;
    this.changed();
  }

  /** Arrow keys and paging: move the cursor by delta rows, extending with ⇧. */
  move(delta: number, extend: boolean) {
    const view = this.view;
    if (view.length === 0) return;
    const current = this.cursor ? view.indexOf(view.store.slotOf(this.cursor) ?? -1) : -1;
    const target = Math.max(0, Math.min(view.length - 1, current < 0 ? (delta > 0 ? 0 : view.length - 1) : current + delta));
    const hash = view.store.hash[view.order[target]];
    if (extend) {
      if (!this.anchor) this.anchor = this.cursor ?? hash;
      this.click(hash, { range: true });
    } else this.click(hash);
  }

  /** The cursor's row index, for scrolling it into view. */
  cursorIndex(): number {
    return this.cursor ? this.view.indexOf(this.view.store.slotOf(this.cursor) ?? -1) : -1;
  }
}
