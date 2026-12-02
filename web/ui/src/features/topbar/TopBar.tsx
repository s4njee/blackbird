import { Logo } from "../../components/Logo";
import { A } from "../../lib/links";
import { createMemo, createSignal } from "solid-js";
import { Button } from "../../components/Button";
import { Icon } from "../../components/Icon";
import { Input } from "../../components/Field";
import { Sparkline } from "../../components/Sparkline";
import { live, view } from "../../lib/app";
import { openAdd, openDialog } from "../../lib/dialogs";
import { Tooltip } from "../../components/Tooltip";
import { rate } from "../../lib/table/format";
import { RatesPopover } from "./RatesPopover";
import "./topbar.css";

let filterInput: HTMLInputElement | undefined;

/** Focuses the filter field (the `/` shortcut). */
export function focusFilter() {
  filterInput?.focus();
  filterInput?.select();
}

export function TopBar() {
  const [popover, setPopover] = createSignal(false, { ownedWrite: true });
  // The last five minutes of samples (one per second).
  const recent = createMemo(() => live.history().slice(-300));
  let searchTimer: ReturnType<typeof setTimeout> | undefined;
  const search = (value: string) => {
    clearTimeout(searchTimer);
    // Debounced like the design asks (~150 ms).
    searchTimer = setTimeout(() => view.setFilter({ ...view.state.filter, search: value || undefined }), 150);
  };
  return (
    <header class="topbar">
      <A class="brand" href="/">
        <Logo class="logo-mark" size={22} />
        <span class="wordmark">Blackbird</span>
      </A>
      <span class="topbar-divider" aria-hidden="true" />
      <div class="rates-anchor">
        {/* The accessible name contains the visible rates, so speech users can say them. */}
        <button type="button" class="rates num" aria-expanded={popover() ? "true" : "false"} aria-haspopup="dialog" onClick={() => setPopover(!popover())}>
          <span class="rate-glyph rate-glyph-down" aria-hidden="true">▼</span>
          <span class="visually-hidden">Download</span>
          <span>{rate(live.global()?.down ?? 0)}</span>
          <span class="rate-glyph rate-glyph-up" aria-hidden="true">▲</span>
          <span class="visually-hidden">Upload</span>
          <span>{rate(live.global()?.up ?? 0)}</span>
          <span class="visually-hidden">, speed limits</span>
          {live.global()?.altLimits && <Icon name="gauge" class="rate-alt" label="Alternative limits on" />}
        </button>
        {popover() && <RatesPopover onClose={() => setPopover(false)} />}
      </div>
      <Sparkline label="Download and upload over the last 5 minutes" down={recent().map((p) => p.down)} up={recent().map((p) => p.up)} />
      <span class="topbar-spacer" />
      <Input
        class="topbar-filter"
        label="Filter torrents"
        hideLabel
        icon="search"
        placeholder="Filter torrents…"
        value={view.filter().search ?? ""}
        ref={(el) => (filterInput = el)}
        end={
          <Tooltip text="Words match names; also label:, tracker:, path:, hash: and status:">
            <span class="filter-help" tabindex={0} aria-label="Filter syntax: words match names; also label:, tracker:, path:, hash: and status:">?</span>
          </Tooltip>
        }
        onInput={search}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            (e.currentTarget as HTMLInputElement).value = "";
            view.setFilter({ ...view.state.filter, search: undefined });
            document.querySelector<HTMLElement>(".table-body")?.focus();
          }
        }}
      />
      <Button variant="primary" icon="plus" tip="Add magnet links or .torrent files" shortcut="Ctrl+U" onClick={() => openAdd({ mode: "magnet" })}>
        Add torrent
      </Button>
      <Button variant="icon" class="topbar-icon" label="Keyboard shortcuts" tip="Keyboard shortcuts" shortcut="?" onClick={() => openDialog({ kind: "shortcuts" })}>
        <span class="topbar-glyph" aria-hidden="true">?</span>
      </Button>
      <A class="button button-icon topbar-icon" href="/settings/general" aria-label="Settings">
        <Icon name="settings" size={14} />
      </A>
    </header>
  );
}
