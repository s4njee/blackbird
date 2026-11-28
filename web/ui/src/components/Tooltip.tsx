import type { JSX } from "@solidjs/web";
import { createUniqueId } from "solid-js";

/** Shows text (and a shortcut) under its child on hover and keyboard focus. */
export function Tooltip(props: { text: string; shortcut?: string; children: JSX.Element }) {
  const id = createUniqueId();
  return (
    <span class="tooltip-anchor" aria-describedby={id}>
      {props.children}
      <span class="tooltip" role="tooltip" id={id}>
        {props.text}
        {props.shortcut && <kbd class="tooltip-key">{props.shortcut}</kbd>}
      </span>
    </span>
  );
}
