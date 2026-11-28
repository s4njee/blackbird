// The /api/live WebSocket: reconnects with backoff, feeds the store, and
// tells the server what the user is looking at.
import { createSignal, type Accessor, type Setter } from "solid-js";
import { basePath, loadSession } from "../api";
import type {
  ClientFrame,
  DetailTab,
  Event as LiveEvent,
  GlobalData,
  Hello,
  HistoryPoint,
  ServerFrame,
} from "./protocol";
import { LiveStore, StreamGap } from "./store";

export type ServerState = "connecting" | "open" | "retrying";
export type DetailFrame = Extract<ServerFrame, { t: "detail" }>;

const minBackoff = 1000;
const maxBackoff = 15000;
const historyLimit = 3600;
const visibleDelay = 250;

export interface LiveOptions {
  /** Called when the session has ended; the caller shows the login page. */
  onSignedOut?: () => void;
  /** Overridable for tests. */
  socket?: (url: string) => WebSocket;
  checkSession?: () => Promise<boolean>;
}

export class Live {
  readonly store = new LiveStore();
  readonly hello: Accessor<Hello | null>;
  readonly global: Accessor<GlobalData | null>;
  readonly history: Accessor<HistoryPoint[]>;
  readonly detail: Accessor<DetailFrame | null>;
  private detailCache = new Map<DetailTab, DetailFrame>();
  private cachedHash: string | null = null;
  readonly server: Accessor<ServerState>;
  /** When the next reconnection attempt starts (ms since the epoch). */
  readonly retryAt: Accessor<number>;
  private setHello: Setter<Hello | null>;
  private setGlobal: Setter<GlobalData | null>;
  private setHistory: Setter<HistoryPoint[]>;
  private setDetail: Setter<DetailFrame | null>;
  private setServer: Setter<ServerState>;
  private setRetryAt: Setter<number>;

  private ws: WebSocket | null = null;
  private backoff = minBackoff;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private visibleTimer: ReturnType<typeof setTimeout> | undefined;
  private stopped = true;
  private focusFrame: ClientFrame = { t: "focus", hash: null, tab: "files" };
  private visibleIds: number[] = [];
  private eventListeners = new Set<(event: LiveEvent) => void>();
  private historyPoints: HistoryPoint[] = [];

  constructor(private options: LiveOptions = {}) {
    [this.hello, this.setHello] = createSignal<Hello | null>(null, { ownedWrite: true });
    [this.global, this.setGlobal] = createSignal<GlobalData | null>(null, { ownedWrite: true });
    [this.history, this.setHistory] = createSignal<HistoryPoint[]>([], { ownedWrite: true });
    [this.detail, this.setDetail] = createSignal<DetailFrame | null>(null, { ownedWrite: true });
    [this.server, this.setServer] = createSignal<ServerState>("connecting", { ownedWrite: true });
    [this.retryAt, this.setRetryAt] = createSignal(0, { ownedWrite: true });
  }

  url(): string {
    const scheme = window.location.protocol === "https:" ? "wss" : "ws";
    return `${scheme}://${window.location.host}${basePath()}api/live`;
  }

  start() {
    if (!this.stopped) return;
    this.stopped = false;
    document.addEventListener("visibilitychange", this.onVisibility);
    this.connect();
  }

  stop() {
    this.stopped = true;
    document.removeEventListener("visibilitychange", this.onVisibility);
    clearTimeout(this.timer);
    clearTimeout(this.visibleTimer);
    this.ws?.close();
    this.ws = null;
  }

  onEvent(listener: (event: LiveEvent) => void): () => void {
    this.eventListeners.add(listener);
    return () => this.eventListeners.delete(listener);
  }

  /** Which torrent and tab the detail panel shows. */
  focus(hash: string | null, tab: DetailTab) {
    this.focusFrame = { t: "focus", hash, tab };
    // The last frame of each tab for this torrent shows at once; the poll refreshes it.
    if (hash !== this.cachedHash) {
      this.detailCache.clear();
      this.cachedHash = hash;
    }
    this.setDetail(this.detailCache.get(tab) ?? null);
    this.send(this.focusFrame);
  }

  /** Ids on screen, as a polling hint. Debounced; at most 200. */
  visible(ids: number[]) {
    this.visibleIds = ids.slice(0, 200);
    clearTimeout(this.visibleTimer);
    this.visibleTimer = setTimeout(() => this.send({ t: "visible", ids: this.visibleIds }), visibleDelay);
  }

  private send(frame: ClientFrame) {
    if (this.ws?.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify(frame));
  }

  private onVisibility = () => {
    this.send({ t: "visibility", hidden: document.visibilityState === "hidden" });
  };

  private connect() {
    this.setServer(this.ws ? "retrying" : this.server());
    const ws = (this.options.socket ?? ((url) => new WebSocket(url)))(this.url());
    this.ws = ws;
    ws.onopen = () => {
      this.send({ t: "sub", torrents: true, global: true, history: true });
      if (document.visibilityState === "hidden") this.onVisibility();
      if (this.focusFrame.t === "focus" && this.focusFrame.hash) this.send(this.focusFrame);
      if (this.visibleIds.length) this.send({ t: "visible", ids: this.visibleIds });
    };
    ws.onmessage = (message) => {
      if (this.ws !== ws) return;
      try {
        this.receive(JSON.parse(message.data as string) as ServerFrame);
      } catch (error) {
        // A gap or a malformed frame: start over with a fresh snapshot.
        if (!(error instanceof StreamGap)) console.error("live frame", error);
        ws.close();
      }
    };
    ws.onclose = () => {
      if (this.ws !== ws) return;
      this.ws = null;
      if (this.stopped) return;
      this.setServer("retrying");
      void this.retry();
    };
  }

  private async retry() {
    const delay = this.backoff;
    this.backoff = Math.min(this.backoff * 2, maxBackoff);
    this.setRetryAt(Date.now() + delay);
    this.timer = setTimeout(async () => {
      if (this.stopped) return;
      try {
        const signedIn = await (this.options.checkSession ?? loadSession)();
        if (!signedIn) {
          this.stop();
          this.options.onSignedOut?.();
          return;
        }
      } catch {
        // The server is still unreachable; the socket attempt will say so.
      }
      if (!this.stopped) this.connect();
    }, delay);
  }

  private receive(frame: ServerFrame) {
    switch (frame.t) {
      case "hello":
        this.backoff = minBackoff;
        this.store.hello(frame);
        this.setHello(frame);
        this.setServer("open");
        break;
      case "snapshot":
        this.store.snapshot(frame);
        break;
      case "delta":
        this.store.delta(frame);
        break;
      case "resync":
        this.store.clear();
        break;
      case "global":
        this.setGlobal(frame.data);
        this.historyPoints.push(frame.point);
        if (this.historyPoints.length > historyLimit) this.historyPoints.splice(0, this.historyPoints.length - historyLimit);
        this.setHistory([...this.historyPoints]);
        break;
      case "history":
        this.historyPoints = frame.points.slice(-historyLimit);
        this.setHistory([...this.historyPoints]);
        break;
      case "detail":
        if (this.focusFrame.t === "focus" && frame.hash === this.focusFrame.hash) {
          this.detailCache.set(frame.tab, frame);
          if (frame.tab === this.focusFrame.tab) this.setDetail(frame);
        }
        break;
      case "event":
        for (const listener of this.eventListeners) listener(frame);
        break;
    }
  }
}

