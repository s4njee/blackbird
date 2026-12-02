import { aria } from "./aria";
import type { JSX } from "@solidjs/web";
import { createUniqueId } from "solid-js";
import { Icon, type IconName } from "./Icon";

interface InputProps {
  value?: string;
  placeholder?: string;
  label: string;
  /** Hide the label visually but keep it for screen readers. */
  hideLabel?: boolean;
  icon?: IconName;
  /** Shown at the input's right edge, inside its border. */
  end?: JSX.Element;
  type?: string;
  autocomplete?: string;
  disabled?: boolean;
  class?: string;
  invalid?: string;
  onInput?: (value: string) => void;
  onKeyDown?: (event: KeyboardEvent) => void;
  ref?: (el: HTMLInputElement) => void;
}

export function Input(props: InputProps) {
  const id = createUniqueId();
  return (
    <div class={["field", props.class]}>
      <label for={id} class={{ "field-label": true, "visually-hidden": props.hideLabel }}>
        {props.label}
      </label>
      <div class={["input", { "input-invalid": !!props.invalid }]}>
        {props.icon && <Icon name={props.icon} class="input-icon" />}
        <input
          id={id}
          ref={props.ref}
          type={props.type ?? "text"}
          autocomplete={props.autocomplete}
          value={props.value ?? ""}
          placeholder={props.placeholder}
          disabled={props.disabled}
          aria-invalid={props.invalid ? "true" : undefined}
          aria-describedby={props.invalid ? `${id}-error` : undefined}
          onInput={(e) => props.onInput?.(e.currentTarget.value)}
          onKeyDown={(e) => props.onKeyDown?.(e)}
        />
        {props.end}
      </div>
      {props.invalid && (
        <span class="field-error" id={`${id}-error`}>
          {props.invalid}
        </span>
      )}
    </div>
  );
}

export interface Option {
  value: string;
  label: string;
}

export function Select(props: { label: string; value: string; options: Option[]; hideLabel?: boolean; onChange?: (value: string) => void }) {
  const id = createUniqueId();
  return (
    <div class="field">
      <label for={id} class={{ "field-label": true, "visually-hidden": props.hideLabel }}>
        {props.label}
      </label>
      <select id={id} class="select" value={props.value} onChange={(e) => props.onChange?.(e.currentTarget.value)}>
        {props.options.map((o) => (
          <option value={o.value} selected={o.value === props.value}>
            {o.label}
          </option>
        ))}
      </select>
    </div>
  );
}

export function Checkbox(props: {
  checked: boolean;
  label: string;
  hideLabel?: boolean;
  indeterminate?: boolean;
  disabled?: boolean;
  onChange?: (checked: boolean, event: MouseEvent) => void;
}): JSX.Element {
  return (
    <label class="checkbox">
      <input
        type="checkbox"
        checked={props.checked}
        disabled={props.disabled}
        ref={(el) => (el.indeterminate = !!props.indeterminate)}
        onClick={(e) => props.onChange?.(e.currentTarget.checked, e)}
      />
      <span class={{ "visually-hidden": props.hideLabel }}>{props.label}</span>
    </label>
  );
}

export function SegmentedControl(props: { label: string; value: string; options: Option[]; onChange?: (value: string) => void }) {
  const move = (event: KeyboardEvent) => {
    const index = props.options.findIndex((o) => o.value === props.value);
    const step = event.key === "ArrowRight" || event.key === "ArrowDown" ? 1 : event.key === "ArrowLeft" || event.key === "ArrowUp" ? -1 : 0;
    if (!step) return;
    event.preventDefault();
    const next = props.options[(index + step + props.options.length) % props.options.length];
    props.onChange?.(next.value);
    const group = event.currentTarget as HTMLElement;
    queueMicrotask(() => group.querySelector<HTMLElement>(`[data-value="${CSS.escape(next.value)}"]`)?.focus());
  };
  return (
    <div class="segmented" role="radiogroup" aria-label={props.label} onKeyDown={move}>
      {props.options.map((o) => (
        <button
          type="button"
          role="radio"
          data-value={o.value}
          aria-checked={aria(o.value === props.value)}
          tabindex={o.value === props.value ? 0 : -1}
          class={["segment", { "segment-active": o.value === props.value }]}
          onClick={() => props.onChange?.(o.value)}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

export type ChipTone = "neutral" | "accent" | "up" | "warn" | "apps" | "error" | "dim";

export function Chip(props: { tone?: ChipTone; children: JSX.Element }) {
  return <span class={["chip", `chip-${props.tone ?? "neutral"}`]}>{props.children}</span>;
}
