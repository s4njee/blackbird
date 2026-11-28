import { afterEach, beforeEach, expect, test, vi } from "vitest";
import frames from "./testdata/fakelive-200.json";
import { Live } from "./connection";

class FakeSocket {
  static all: FakeSocket[] = [];
  readyState = 0;
  sent: unknown[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((m: { data: string }) => void) | null = null;
  onclose: (() => void) | null = null;
  constructor(readonly url: string) {
    FakeSocket.all.push(this);
  }
  send(data: string) {
    this.sent.push(JSON.parse(data));
  }
  open() {
    this.readyState = 1;
    this.onopen?.();
  }
  deliver(frame: unknown) {
    this.onmessage?.({ data: JSON.stringify(frame) });
  }
  close() {
    this.readyState = 3;
    this.onclose?.();
  }
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("WebSocket", { OPEN: 1 });
  FakeSocket.all = [];
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function live(checkSession = async () => true, onSignedOut = vi.fn()) {
  const l = new Live({ socket: (url) => new FakeSocket(url) as unknown as WebSocket, checkSession, onSignedOut });
  l.start();
  return { l, onSignedOut };
}

test("subscribes, applies frames and sends hints", async () => {
  const { l } = live();
  const ws = FakeSocket.all[0];
  expect(ws.url).toBe("ws://localhost:3000/api/live");
  ws.open();
  expect(ws.sent[0]).toEqual({ t: "sub", torrents: true, global: true, history: true });
  for (const frame of frames) ws.deliver(frame);
  expect(l.store.count).toBe(200);
  l.focus("0000000000000000000000000000000000000002", "peers");
  expect(ws.sent.at(-1)).toEqual({ t: "focus", hash: "0000000000000000000000000000000000000002", tab: "peers" });
  l.visible([1, 2]);
  l.visible([3, 4]);
  vi.advanceTimersByTime(260);
  expect(ws.sent.filter((f) => (f as { t: string }).t === "visible")).toEqual([{ t: "visible", ids: [3, 4] }]);
  l.stop();
});

test("reconnects with backoff, resends hints and recovers from a gap", async () => {
  const { l } = live();
  let ws = FakeSocket.all[0];
  ws.open();
  ws.deliver(frames[0]);
  ws.deliver(frames[1]);
  l.focus("0000000000000000000000000000000000000002", "files");
  ws.close();
  expect(l.server()).toBe("connecting"); // reads lag until flush
  await vi.advanceTimersByTimeAsync(999);
  expect(FakeSocket.all).toHaveLength(1);
  await vi.advanceTimersByTimeAsync(1);
  ws = FakeSocket.all[1];
  ws.open();
  expect(ws.sent).toContainEqual({ t: "focus", hash: "0000000000000000000000000000000000000002", tab: "files" });
  // Backoff doubles without a hello: the next wait is 2 s.
  ws.close();
  await vi.advanceTimersByTimeAsync(1999);
  expect(FakeSocket.all).toHaveLength(2);
  await vi.advanceTimersByTimeAsync(1);
  ws = FakeSocket.all[2];
  ws.open();
  ws.deliver(frames[0]);
  ws.deliver(frames[1]);
  // A delta out of sequence closes the socket for a fresh snapshot.
  ws.deliver({ ...frames.find((f) => f.t === "delta"), seq: 999 });
  expect(ws.readyState).toBe(3);
  await vi.advanceTimersByTimeAsync(1000); // hello reset the backoff
  expect(FakeSocket.all).toHaveLength(4);
  l.stop();
});

test("stops and reports sign-out when the session ended", async () => {
  const { onSignedOut } = live(async () => false);
  FakeSocket.all[0].close();
  await vi.advanceTimersByTimeAsync(1000);
  expect(onSignedOut).toHaveBeenCalledOnce();
  expect(FakeSocket.all).toHaveLength(1);
});
