import { icons, type IconName } from "./icons";

/** A 24×24 icon drawn at the given size, decorative unless labelled. */
export function Icon(props: { name: IconName; size?: number; label?: string; class?: string }) {
  return (
    <svg
      class={["icon", props.class]}
      width={props.size ?? 12}
      height={props.size ?? 12}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      stroke-width={icons[props.name].width}
      stroke-linecap="round"
      stroke-linejoin="round"
      role={props.label ? "img" : undefined}
      aria-label={props.label}
      aria-hidden={props.label ? undefined : "true"}
      innerHTML={icons[props.name].body}
    />
  );
}

export type { IconName };
