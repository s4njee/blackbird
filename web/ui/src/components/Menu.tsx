import { aria } from "./aria";
import type { JSX } from "@solidjs/web";
import { Portal } from "@solidjs/web";
import { createSignal, For, onSettled, Show } from "solid-js";
import { Icon } from "./Icon";

export interface MenuItem {
  id: string;
  label: string;
  shortcut?: string;
  danger?: boolean;
  disabled?: boolean;
  /** A separator goes before this item. */
  separator?: boolean;
  items?: MenuItem[];
  /** A checkable item: true, false, or "mixed" when it applies to part of the selection. */
  checked?: boolean | "mixed";
  onSelect?: () => void;
}

/**
 * A context menu at (x, y), clamped to the viewport. Arrow keys move, Enter
 * selects, → opens and ← closes a submenu, letters jump to the next item
 * starting with them, and Esc, an outside click or scrolling dismisses it.
 */
export function Menu(props: { x: number; y: number; items: MenuItem[]; label: string; onClose: () => void; submenu?: boolean }) {
  let el: HTMLDivElement = undefined as unknown as HTMLDivElement;
  const [open, setOpen] = createSignal<string | null>(null);
  const [position, setPosition] = createSignal({ x: props.x, y: props.y });

  const buttons = () => [...el.querySelectorAll<HTMLButtonElement>(":scope > .menu-item:not(:disabled)")];
  const focusAt = (index: number) => {
    const list = buttons();
    list[(index + list.length) % list.length]?.focus();
  };

  onSettled(() => {
    const rect = el.getBoundingClientRect();
    const x = Math.max(4, Math.min(props.x, window.innerWidth - rect.width - 4));
    const y = Math.max(4, Math.min(props.y, window.innerHeight - rect.height - 4));
    setPosition({ x, y });
    if (!props.submenu) focusAt(0);
    else buttons()[0]?.focus();
    if (props.submenu) return;
    const outside = (event: Event) => {
      if (!(event.target instanceof Node) || !el.contains(event.target) && !(event.target as Element).closest?.(".menu")) props.onClose();
    };
    // A scroll still settling from the click that opened the menu (scroll
    // into view) must not close it, so dismiss-on-scroll arms a frame later.
    let armed = false;
    requestAnimationFrame(() => requestAnimationFrame(() => (armed = true)));
    const scroll = (event: Event) => {
      if (armed && (!(event.target instanceof Node) || !el.contains(event.target))) props.onClose();
    };
    document.addEventListener("pointerdown", outside, true);
    window.addEventListener("scroll", scroll, true);
    window.addEventListener("blur", props.onClose);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("scroll", scroll, true);
      window.removeEventListener("blur", props.onClose);
    };
  });

  const choose = (item: MenuItem, button: HTMLElement) => {
    if (item.disabled) return;
    if (item.items) {
      setOpen(item.id);
      return;
    }
    props.onClose();
    item.onSelect?.();
    button.blur();
  };

  const keydown = (event: KeyboardEvent) => {
    const list = buttons();
    const index = list.indexOf(document.activeElement as HTMLButtonElement);
    switch (event.key) {
      case "ArrowDown":
        focusAt(index + 1);
        break;
      case "ArrowUp":
        focusAt(index - 1);
        break;
      case "Home":
        focusAt(0);
        break;
      case "End":
        focusAt(-1);
        break;
      case "ArrowRight": {
        const item = props.items.find((i) => i.id === list[index]?.dataset.id);
        if (item?.items) setOpen(item.id);
        break;
      }
      case "ArrowLeft":
      case "Escape":
        if (props.submenu || event.key === "Escape") props.onClose();
        break;
      default:
        if (event.key.length === 1 && /\S/.test(event.key)) {
          // Typeahead: the next enabled item starting with the letter.
          const letter = event.key.toLowerCase();
          const start = index + 1;
          for (let i = 0; i < list.length; i++) {
            const candidate = list[(start + i) % list.length];
            if (candidate.textContent?.trim().toLowerCase().startsWith(letter)) {
              candidate.focus();
              break;
            }
          }
          break;
        }
        return;
    }
    event.preventDefault();
    event.stopPropagation();
  };

  const menu = (
    <div
      ref={(node) => (el = node)}
      class="menu"
      role="menu"
      aria-label={props.label}
      style={{ left: `${position().x}px`, top: `${position().y}px` }}
      onKeyDown={keydown}
      onContextMenu={(e) => e.preventDefault()}
    >
      <For each={props.items}>
        {(item) => (
          <>
            {item.separator && <div class="menu-separator" role="separator" />}
            <button
              type="button"
              role={item.checked === undefined ? "menuitem" : "menuitemcheckbox"}
              aria-checked={item.checked === undefined ? undefined : item.checked === "mixed" ? "mixed" : aria(item.checked)}
              class={["menu-item", { "menu-item-danger": item.danger }]}
              data-id={item.id}
              disabled={item.disabled}
              aria-haspopup={item.items ? "menu" : undefined}
              aria-expanded={item.items ? aria(open() === item.id) : undefined}
              tabindex={-1}
              onClick={(e) => choose(item, e.currentTarget)}
              onPointerMove={(e) => {
                // Only a moving pointer takes focus, not one the menu opened under.
                if (document.activeElement === e.currentTarget) return;
                e.currentTarget.focus();
                setOpen(item.items ? item.id : null);
              }}
            >
              {item.checked !== undefined && (
                <span class="menu-check" aria-hidden="true">
                  {item.checked === "mixed" ? "–" : item.checked ? "✓" : ""}
                </span>
              )}
              <span class="menu-label">{item.label}</span>
              {item.shortcut && <span class="menu-shortcut">{item.shortcut}</span>}
              {item.items && <Icon name="chevron-right" class="menu-chevron" />}
            </button>
            <Show when={open() === item.id && item.items}>
              {(items) => (
                <SubmenuAt anchor={el} id={item.id} items={items()} onClose={() => setOpen(null)} onDone={props.onClose} />
              )}
            </Show>
          </>
        )}
      </For>
    </div>
  );
  return props.submenu ? menu : <Portal mount={document.body}>{menu}</Portal>;
}

function SubmenuAt(props: { anchor: HTMLElement; id: string; items: MenuItem[]; onClose: () => void; onDone: () => void }): JSX.Element {
  const row = props.anchor.querySelector<HTMLElement>(`[data-id="${CSS.escape(props.id)}"]`);
  const rect = row?.getBoundingClientRect() ?? props.anchor.getBoundingClientRect();
  const items = props.items.map((item) => ({ ...item, onSelect: () => (props.onDone(), item.onSelect?.()) }));
  return (
    <Portal mount={document.body}>
      <Menu
        x={rect.right - 2}
        y={rect.top - 4}
        items={items}
        label={row?.textContent ?? "Submenu"}
        submenu
        onClose={() => {
          props.onClose();
          row?.focus();
        }}
      />
    </Portal>
  );
}
