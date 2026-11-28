import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal, flush } from "solid-js";
import { afterEach, describe, expect, test, vi } from "vitest";
import { Button } from "./Button";
import { Checkbox, Chip, Input, SegmentedControl, Select } from "./Field";
import { Menu } from "./Menu";
import { Modal } from "./Modal";
import { ProgressBar, progressLabel, progressState } from "./Progress";
import { Sparkline, sparklinePoints } from "./Sparkline";
import { Splitter } from "./Splitter";
import { Tabs } from "./Tabs";
import { Toasts, toast, toasts } from "./Toast";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("Button", () => {
  test("variants, labels, tooltips and clicks", () => {
    const click = vi.fn();
    const view = render(() => (
      <>
        <Button variant="primary" icon="plus" onClick={click}>Add torrent</Button>
        <Button variant="icon" icon="settings" label="Settings" tip="Settings" shortcut="Ctrl+," />
        <Button disabled onClick={click}>Pause</Button>
      </>
    ));
    fireEvent.click(view.getByRole("button", { name: "Add torrent" }));
    fireEvent.click(view.getByRole("button", { name: "Pause" }));
    expect(click).toHaveBeenCalledTimes(1);
    const settings = view.getByRole("button", { name: "Settings" });
    expect(settings.classList.contains("button-icon")).toBe(true);
    expect(settings.getAttribute("aria-keyshortcuts")).toBe("Ctrl+,");
    expect(view.getByRole("tooltip").textContent).toBe("SettingsCtrl+,");
  });
});

describe("fields", () => {
  test("input reports typing and shows errors", () => {
    const input = vi.fn();
    const view = render(() => <Input label="Port" value="70000" invalid="Expected 1–65535" onInput={input} />);
    const box = view.getByLabelText("Port") as HTMLInputElement;
    expect(box.getAttribute("aria-invalid")).toBe("true");
    expect(view.getByText("Expected 1–65535")).toBeTruthy();
    fireEvent.input(box, { target: { value: "51413" } });
    expect(input).toHaveBeenCalledWith("51413");
  });

  test("select, checkbox, segmented control and chip", () => {
    const changed = vi.fn();
    const checked = vi.fn();
    const [mode, setMode] = createSignal("magnet");
    const view = render(() => (
      <>
        <Select label="Label" value="iso" onChange={changed} options={[{ value: "iso", label: "iso" }, { value: "apps", label: "apps" }]} />
        <Checkbox label="Start immediately" checked={false} onChange={checked} />
        <SegmentedControl label="Source" value={mode()} onChange={setMode} options={[{ value: "magnet", label: "Magnet" }, { value: "file", label: "File" }]} />
        <Chip tone="accent">iso</Chip>
      </>
    ));
    fireEvent.change(view.getByLabelText("Label"), { target: { value: "apps" } });
    expect(changed).toHaveBeenCalledWith("apps");
    fireEvent.click(view.getByLabelText("Start immediately"));
    expect(checked.mock.calls[0][0]).toBe(true);
    const magnet = view.getByRole("radio", { name: "Magnet" });
    expect(magnet.getAttribute("aria-checked")).toBe("true");
    fireEvent.keyDown(magnet, { key: "ArrowRight" });
    flush();
    expect(mode()).toBe("file");
    expect(view.getByRole("radio", { name: "File" }).getAttribute("aria-checked")).toBe("true");
    expect(view.getByText("iso", { selector: ".chip" }).classList.contains("chip-accent")).toBe(true);
  });
});

describe("progress", () => {
  test("follows the design's colour and label rules", () => {
    expect(progressState(1, true)).toBe("complete");
    expect(progressState(0.4, true)).toBe("stopped");
    expect(progressState(0.4, false)).toBe("active");
    expect(progressLabel(1)).toBe("100%");
    expect(progressLabel(0.6149)).toBe("61.4%");
    expect(progressLabel(0.9999)).toBe("99.9%");
    const view = render(() => <ProgressBar fraction={0.614} />);
    const bar = view.getByRole("progressbar");
    expect(bar.getAttribute("aria-valuenow")).toBe("61.4");
    expect(bar.classList.contains("progress-active")).toBe(true);
  });
});

describe("menu", () => {
  test("keyboard, typeahead, submenus and dismissal", async () => {
    const start = vi.fn();
    const iso = vi.fn();
    const close = vi.fn();
    render(() => (
      <Menu
        label="Torrent actions"
        x={5000}
        y={5000}
        onClose={close}
        items={[
          { id: "start", label: "Start", onSelect: start },
          { id: "pause", label: "Pause", disabled: true },
          { id: "label", label: "Set label", items: [{ id: "iso", label: "iso", onSelect: iso }] },
          { id: "remove", label: "Remove", danger: true, separator: true },
        ]}
      />
    ));
    await Promise.resolve();
    flush();
    const menu = screen.getByRole("menu", { name: "Torrent actions" });
    // Clamped into the viewport.
    expect(parseInt(menu.style.left)).toBeLessThan(window.innerWidth);
    expect(document.activeElement?.textContent).toBe("Start");
    fireEvent.keyDown(menu, { key: "ArrowDown" }); // skips the disabled item
    expect(document.activeElement?.textContent).toContain("Set label");
    fireEvent.keyDown(menu, { key: "r" });
    expect(document.activeElement?.textContent).toBe("Remove");
    expect(screen.getByRole("menuitem", { name: "Remove" }).classList.contains("menu-item-danger")).toBe(true);
    fireEvent.click(screen.getByRole("menuitem", { name: /Set label/ }));
    flush();
    await Promise.resolve();
    flush();
    fireEvent.click(screen.getByRole("menuitem", { name: "iso" }));
    expect(iso).toHaveBeenCalledOnce();
    expect(close).toHaveBeenCalled();
    close.mockClear();
    fireEvent.pointerDown(document.body);
    expect(close).toHaveBeenCalled();
    close.mockClear();
    fireEvent.keyDown(menu, { key: "Escape" });
    expect(close).toHaveBeenCalled();
  });
});

describe("modal", () => {
  test("traps focus, closes on Esc and returns focus", async () => {
    const [open, setOpen] = createSignal(false);
    const view = render(() => (
      <>
        <button type="button" onClick={() => setOpen(true)}>Open</button>
        {open() && (
          <Modal title="Remove?" onClose={() => setOpen(false)} footer={<button type="button">Remove</button>}>
            <input aria-label="Name" />
          </Modal>
        )}
      </>
    ));
    const opener = view.getByRole("button", { name: "Open" });
    opener.focus();
    fireEvent.click(opener);
    flush();
    await Promise.resolve();
    flush();
    const dialog = screen.getByRole("dialog", { name: "Remove?" });
    expect(dialog.getAttribute("aria-modal")).toBe("true");
    expect(document.activeElement?.getAttribute("aria-label")).toBe("Close");
    screen.getByRole("button", { name: "Remove" }).focus();
    fireEvent.keyDown(dialog, { key: "Tab" });
    expect(document.activeElement?.getAttribute("aria-label")).toBe("Close");
    fireEvent.keyDown(dialog, { key: "Escape" });
    flush();
    await Promise.resolve();
    flush();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(opener);
  });
});

describe("tabs, splitter, sparkline, toasts", () => {
  test("tabs move with arrow keys", () => {
    const [tab, setTab] = createSignal("files");
    const view = render(() => <Tabs label="Details" idPrefix="t" active={tab()} onChange={setTab} tabs={[{ id: "files", label: "Files" }, { id: "peers", label: "Peers" }]} />);
    fireEvent.keyDown(view.getByRole("tablist"), { key: "ArrowRight" });
    flush();
    expect(tab()).toBe("peers");
    expect(view.getByRole("tab", { name: "Peers" }).getAttribute("aria-selected")).toBe("true");
  });

  test("splitter clamps keyboard resizing", () => {
    const sizes: number[] = [];
    const view = render(() => <Splitter label="Resize" orientation="horizontal" value={170} min={160} max={400} direction={-1} onResize={(n) => sizes.push(n)} />);
    const handle = view.getByRole("separator");
    fireEvent.keyDown(handle, { key: "ArrowUp" });
    fireEvent.keyDown(handle, { key: "ArrowDown" });
    expect(sizes).toEqual([186, 160]);
    expect(handle.getAttribute("aria-valuenow")).toBe("170");
  });

  test("sparkline points scale to the largest value", () => {
    expect(sparklinePoints([0, 5, 10], 340, 44)).toBe("0.0,43.0 170.0,22.0 340.0,1.0");
    expect(sparklinePoints([], 340, 44)).toBe("");
    expect(sparklinePoints([3], 340, 44, 6)).toBe("0.0,22.0");
    const view = render(() => <Sparkline label="Rates" down={[1, 2]} up={[2, 1]} />);
    expect(view.getByRole("img", { name: "Rates" }).querySelectorAll("polyline")).toHaveLength(2);
  });

  test("toasts merge repeats and expire", () => {
    vi.useFakeTimers();
    const view = render(() => <Toasts />);
    toast("warn", "Tracker: timed out");
    toast("warn", "Tracker: timed out");
    toast("error", "rtorrent refused");
    flush();
    expect(toasts()).toHaveLength(2);
    expect(view.getByText("×2")).toBeTruthy();
    expect(view.getByRole("alert").textContent).toContain("rtorrent refused");
    vi.advanceTimersByTime(6001);
    flush();
    expect(toasts().map((t) => t.level)).toEqual(["error"]);
    vi.advanceTimersByTime(6001);
    flush();
    expect(toasts()).toHaveLength(0);
  });
});
