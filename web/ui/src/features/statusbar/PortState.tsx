import type { PortStatus } from "../../lib/live/protocol";

/** Port-forwarding help, in the project's docs. */
export const portHelp = "https://github.com/s4njee/blackbird/blob/main/docs/port-forwarding.md";

const labels: Record<PortStatus["status"], string> = {
  open: "open",
  closed: "closed",
  "probably-closed": "probably closed",
  unknown: "unknown",
};

/** Whether rtorrent's port is reachable (E32.3): a link to help, with how it was decided. */
export function PortState(props: { status: PortStatus | undefined | null }) {
  const status = () => props.status?.status ?? "unknown";
  const how = () => props.status?.how ?? "The server hasn't checked the port yet.";
  return (
    <a
      class={["port-state", `port-${status()}`]}
      href={portHelp}
      target="_blank"
      rel="noopener noreferrer"
      title={`${how()} Opens port-forwarding help.`}
      aria-label={`Port ${labels[status()]}: ${how()} Port-forwarding help`}
    >
      <span class="port-dot" aria-hidden="true" />
      {labels[status()]}
    </a>
  );
}
