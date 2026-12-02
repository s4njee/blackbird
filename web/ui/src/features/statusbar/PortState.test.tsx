import { cleanup, render } from "@solidjs/testing-library";
import { afterEach, describe, expect, test } from "vitest";
import { PortState, portHelp } from "./PortState";

afterEach(cleanup);

describe("PortState", () => {
  test.each([
    [{ status: "open", how: "A peer connected to rtorrent in the last hour, so the port is reachable." }, "open"],
    [{ status: "probably-closed", how: "No peer has connected to rtorrent in the last hour while torrents were active." }, "probably closed"],
    [{ status: "closed", how: "check.example couldn't reach the port from outside." }, "closed"],
    [{ status: "unknown", how: "Not enough activity yet." }, "unknown"],
  ] as const)("%o shows %s with how it was decided", (status, label) => {
    const view = render(() => <PortState status={status} />);
    const link = view.getByRole("link", { name: `Port ${label}: ${status.how} Port-forwarding help` });
    expect(link.textContent).toBe(label);
    expect(link.getAttribute("href")).toBe(portHelp);
    expect(link.getAttribute("title")).toBe(`${status.how} Opens port-forwarding help.`);
    expect(link.className).toContain(`port-${status.status}`);
  });

  test("before the first check", () => {
    const view = render(() => <PortState status={undefined} />);
    expect(view.getByRole("link").textContent).toBe("unknown");
  });
});
