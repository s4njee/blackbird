import { aria } from "./aria";
import type { JSX } from "@solidjs/web";

export interface Tab {
  id: string;
  label: string;
}

/** A tab strip; the panel is the caller's, labelled by the active tab. */
export function Tabs(props: { label: string; tabs: Tab[]; active: string; onChange: (id: string) => void; idPrefix: string; end?: JSX.Element }) {
  const keydown = (event: KeyboardEvent) => {
    const index = props.tabs.findIndex((t) => t.id === props.active);
    const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
    const target = event.key === "Home" ? 0 : event.key === "End" ? props.tabs.length - 1 : step ? (index + step + props.tabs.length) % props.tabs.length : -1;
    if (target < 0) return;
    event.preventDefault();
    props.onChange(props.tabs[target].id);
    const strip = event.currentTarget as HTMLElement;
    queueMicrotask(() => strip.querySelector<HTMLElement>(`#${props.idPrefix}-tab-${props.tabs[target].id}`)?.focus());
  };
  return (
    <div class="tabs">
      <div class="tab-list" role="tablist" aria-label={props.label} onKeyDown={keydown}>
        {props.tabs.map((tab) => (
          <button
            type="button"
            role="tab"
            id={`${props.idPrefix}-tab-${tab.id}`}
            aria-selected={aria(tab.id === props.active)}
            aria-controls={`${props.idPrefix}-panel`}
            tabindex={tab.id === props.active ? 0 : -1}
            class={["tab", { "tab-active": tab.id === props.active }]}
            onClick={() => props.onChange(tab.id)}
          >
            {tab.label}
          </button>
        ))}
      </div>
      {props.end && <div class="tab-end">{props.end}</div>}
    </div>
  );
}
