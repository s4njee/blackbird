import type { JSX } from "@solidjs/web";
import { Icon, type IconName } from "./Icon";
import { Tooltip } from "./Tooltip";

export type ButtonVariant = "primary" | "secondary" | "icon" | "danger" | "ghost";

export interface ButtonProps {
  variant?: ButtonVariant;
  /** 24px for the action toolbar; 26–28px otherwise. */
  compact?: boolean;
  icon?: IconName;
  /** Accessible name; required for icon-only buttons. */
  label?: string;
  /** Tooltip text; shortcut is shown beside it. */
  tip?: string;
  shortcut?: string;
  disabled?: boolean;
  pressed?: boolean;
  type?: "button" | "submit";
  class?: string;
  onClick?: (event: MouseEvent) => void;
  ref?: (el: HTMLButtonElement) => void;
  children?: JSX.Element;
}

export function Button(props: ButtonProps) {
  const button = (
    <button
      ref={props.ref}
      type={props.type ?? "button"}
      class={["button", `button-${props.variant ?? "secondary"}`, props.class, { "button-compact": props.compact }]}
      disabled={props.disabled}
      aria-label={props.label}
      aria-pressed={props.pressed === undefined ? undefined : props.pressed ? "true" : "false"}
      aria-keyshortcuts={props.shortcut}
      onClick={(event) => props.onClick?.(event)}
    >
      {props.icon && <Icon name={props.icon} class="button-glyph" size={props.variant === "icon" ? 14 : 10} />}
      {props.children}
    </button>
  );
  return props.tip ? (
    <Tooltip text={props.tip} shortcut={props.shortcut}>
      {button}
    </Tooltip>
  ) : (
    button
  );
}
