import { cleanup, fireEvent, render } from "@solidjs/testing-library";
import { flush } from "solid-js";
import { afterEach, expect, test, vi } from "vitest";
import { Console } from "./App";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test.each([
  [true, "Server is reachable."],
  [false, "Server is unavailable."],
])("reports the result of the health probe (%s)", async (ok, message) => {
  const fetch = vi.fn().mockResolvedValue({ ok });
  vi.stubGlobal("fetch", fetch);
  const view = render(() => <Console />);
  fireEvent.click(view.getByRole("button", { name: "Check server" }));
  flush();
  expect(fetch).toHaveBeenCalledWith("/healthz", { cache: "no-store" });
  await vi.waitFor(() => expect(view.getByRole("status").textContent).toBe(message));
});
