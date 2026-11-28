import type { JSX } from "@solidjs/web";
import { Portal } from "@solidjs/web";
import { createUniqueId, onSettled } from "solid-js";
import { Icon } from "./Icon";

const focusable = 'button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])';

/** A dialog that traps focus, closes on Esc and returns focus where it was. */
export function Modal(props: { title: string; onClose: () => void; width?: "add" | "confirm"; footer?: JSX.Element; children: JSX.Element }) {
  let el: HTMLDivElement = undefined as unknown as HTMLDivElement;
  const id = createUniqueId();
  onSettled(() => {
    const previous = document.activeElement as HTMLElement | null;
    const first = el.querySelector<HTMLElement>("[autofocus]") ?? el.querySelector<HTMLElement>(focusable);
    first?.focus();
    // Esc closes even when focus fell out of the dialog (its button went away).
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      event.preventDefault();
      event.stopPropagation();
      props.onClose();
    };
    document.addEventListener("keydown", escape, true);
    return () => {
      document.removeEventListener("keydown", escape, true);
      previous?.focus?.();
    };
  });
  const keydown = (event: KeyboardEvent) => {
    if (event.key !== "Tab") return;
    const items = [...el.querySelectorAll<HTMLElement>(focusable)];
    if (!items.length) return;
    const first = items[0];
    const last = items[items.length - 1];
    if (event.shiftKey && document.activeElement === first) {
      last.focus();
      event.preventDefault();
    } else if (!event.shiftKey && document.activeElement === last) {
      first.focus();
      event.preventDefault();
    }
  };
  return (
    <Portal mount={document.body}>
      <div class="modal-backdrop" onPointerDown={(e) => e.target === e.currentTarget && props.onClose()}>
        <div ref={(node) => (el = node)} class={["modal", `modal-${props.width ?? "confirm"}`]} role="dialog" aria-modal="true" aria-labelledby={id} onKeyDown={keydown}>
          <header class="modal-header">
            <h2 id={id} class="modal-title">
              {props.title}
            </h2>
            <button type="button" class="modal-close" aria-label="Close" onClick={() => props.onClose()}>
              <Icon name="x" size={14} />
            </button>
          </header>
          <div class="modal-body">{props.children}</div>
          {props.footer && <footer class="modal-footer">{props.footer}</footer>}
        </div>
      </div>
    </Portal>
  );
}
