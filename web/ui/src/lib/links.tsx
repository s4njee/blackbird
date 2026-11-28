import type { JSX } from "@solidjs/web";
import { basePath } from "./api";

/** A console path ("/settings") under the server's base path. */
export function href(path: string): string {
  return basePath() + path.replace(/^\//, "");
}

/** An anchor whose href includes the base path; the router handles the click. */
export function A(props: { href: string; class?: string; "aria-label"?: string; onClick?: () => void; children: JSX.Element }) {
  return (
    <a href={href(props.href)} class={props.class} aria-label={props["aria-label"]} onClick={() => props.onClick?.()}>
      {props.children}
    </a>
  );
}
