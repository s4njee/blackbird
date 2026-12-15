import type { JSX } from "@solidjs/web";
import { createRouter, useLocation, useNavigate } from "@solidjs/router";
import { createEffect, createSignal, onSettled } from "solid-js";
import { Toasts, toast } from "../components/Toast";
import { Dialogs } from "../features/actions/Dialogs";
import { DropOverlay } from "../features/add/DropOverlay";
import { Main } from "../features/layout/Main";
import { NotFound } from "../features/layout/Pages";
import { SettingsPage } from "../features/settings/Settings";
import { TrafficPage, TorrentHistoryPage } from "../features/stats/Activity";
import { StatsPage } from "../features/stats/Stats";
import { ConnectionBanner } from "../features/statusbar/StatusBar";
import { DiskSpaceBanner } from "../features/statusbar/DiskSpaceBanner";
import { TopBar } from "../features/topbar/TopBar";
import { basePath, loadSession, session } from "../lib/api";
import { toastworthy } from "../lib/actions";
import { live, startConsole } from "../lib/app";
import { notifyTorrent } from "../lib/notifications";
import { openAdd } from "../lib/dialogs";
import { Gallery } from "./gallery/Gallery";
import { Login } from "./login/Login";
import "../features/torrents/table.css";

/** The component gallery ships in dev builds and builds made with VITE_GALLERY=1. */
const withGallery = import.meta.env.DEV || import.meta.env.VITE_GALLERY === "1";

const Router = createRouter({
  // The server mounts the console under <meta name="blackbird-base"> (E16.8).
  base: basePath().replace(/\/$/, ""),
  routes: [
    { path: "/", component: Main },
    { path: "/add", component: AddRoute },
    { path: "/settings/:section?", component: SettingsPage },
    { path: "/stats", component: StatsPage },
    { path: "/traffic", component: TrafficPage },
    { path: "/torrent-history", component: TorrentHistoryPage },
    { path: "/login", component: Login },
    ...(withGallery ? [{ path: "/dev/gallery", component: Gallery }] : []),
    { path: "*404", component: NotFound },
  ],
});

/** /add?uri=… (the magnet handler, E19.9): opens Add torrent over the main window. */
function AddRoute() {
  const location = useLocation();
  const navigate = useNavigate();
  onSettled(() => {
    const uri = new URLSearchParams(location.search).get("uri") ?? "";
    navigate("/", { replace: true });
    openAdd({ mode: "magnet", uris: uri || undefined });
  });
  return null;
}

/** Pages shown without signing in. */
const open = (path: string) => path === "/login" || (withGallery && path === "/dev/gallery");

/** An event's message with its torrent's name in front, when there is one. */
function named(hash: string | undefined, message: string): string {
  const slot = hash ? live.store.slotOf(hash) : undefined;
  return slot === undefined ? message : `${live.store.name[slot]}: ${message}`;
}

/** Sends signed-out visitors to /login and remembers where they were going. */
function Shell(props: { children?: JSX.Element }) {
  const location = useLocation();
  const navigate = useNavigate();
  const [checked, setChecked] = createSignal(false, { ownedWrite: true });
  const toLogin = () => {
    const next = location.pathname + location.search;
    navigate(`/login?next=${encodeURIComponent(next)}`, { replace: true });
  };
  onSettled(() => {
    void loadSession()
      .then((signedIn) => {
        if (!signedIn && !open(location.pathname)) toLogin();
      })
      .catch(() => undefined)
      .finally(() => setChecked(true));
    // Daemon events (errors, completions) become toasts.
    return live.onEvent((event) => {
      notifyTorrent(event, named(event.hash, event.message));
      if (event.level !== "info") toast(event.level, named(event.hash, event.message));
      else if (toastworthy(event.message)) toast("info", named(event.hash, event.message));
    });
  });

  const signedIn = () => checked() && session() !== null;
  // The live connection starts once per sign-in and survives route changes.
  // The window waits for the user's preferences, which set its layout.
  const [ready, setReady] = createSignal(false, { ownedWrite: true });
  createEffect(
    () => signedIn(),
    (on) => {
      if (on) void startConsole(toLogin).then(() => setReady(true));
    },
  );

  return (
    <>
      {open(location.pathname) ? (
        props.children
      ) : (
        signedIn() &&
        ready() && (
          <div class="app">
            <TopBar />
            <ConnectionBanner />
            <DiskSpaceBanner />
            {props.children}
            <Dialogs />
            <DropOverlay />
          </div>
        )
      )}
      <Toasts />
    </>
  );
}

export function App() {
  return <Router>{(props) => <Shell>{props.children}</Shell>}</Router>;
}
