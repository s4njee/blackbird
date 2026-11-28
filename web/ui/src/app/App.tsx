import type { JSX } from "@solidjs/web";
import { createRouter, useLocation, useNavigate } from "@solidjs/router";
import { createEffect, createSignal, onSettled } from "solid-js";
import { Toasts, toast } from "../components/Toast";
import { Main } from "../features/layout/Main";
import { NotFound, SettingsPage, StatsPage } from "../features/layout/Pages";
import { ConnectionBanner } from "../features/statusbar/StatusBar";
import { TopBar } from "../features/topbar/TopBar";
import { basePath, loadSession, session } from "../lib/api";
import { live, startConsole } from "../lib/app";
import { Gallery } from "./gallery/Gallery";
import { Login } from "./login/Login";
import "../features/torrents/table.css";

/** The component gallery ships in dev builds and builds made with VITE_GALLERY=1. */
const withGallery = import.meta.env.DEV || import.meta.env.VITE_GALLERY === "1";

const Router = createRouter({
  // The server mounts the console under <meta name="rstorrent-base"> (E16.8).
  base: basePath().replace(/\/$/, ""),
  routes: [
    { path: "/", component: Main },
    { path: "/settings/:section?", component: SettingsPage },
    { path: "/stats", component: StatsPage },
    { path: "/login", component: Login },
    ...(withGallery ? [{ path: "/dev/gallery", component: Gallery }] : []),
    { path: "*404", component: NotFound },
  ],
});

/** Pages shown without signing in. */
const open = (path: string) => path === "/login" || (withGallery && path === "/dev/gallery");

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
      if (event.level !== "info") toast(event.level, event.message);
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
            {props.children}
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
