import icon from "../assets/blackbird-icon.jpg";

/** The Blackbird icon (docs/design/blackbird-icon.jpg, scaled for the UI). */
export function Logo(props: { size?: number; class?: string }) {
  return <img class={["logo", props.class]} src={icon} width={props.size ?? 22} height={props.size ?? 22} alt="" />;
}
