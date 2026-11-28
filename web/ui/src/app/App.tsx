import { createSignal, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { createRouter, useLocation, useNavigate } from "@solidjs/router";
import { loadSession, session } from "../lib/api";
import { Login } from "./login/Login";

type ProbeState = "ready" | "checking" | "up" | "down";

const probeText: Record<ProbeState, string> = {
  ready: "",
  checking: "Checking the server…",
  up: "Server is reachable.",
  down: "Server is unavailable.",
};

export function Console() {
  const [state, setState] = createSignal<ProbeState>("ready");

  async function checkServer() {
    setState("checking");
    try {
      const response = await fetch("/healthz", { cache: "no-store" });
      setState(response.ok ? "up" : "down");
    } catch {
      setState("down");
    }
  }

  return (
    <>
      <h1>Torrents</h1>
      <button type="button" onClick={checkServer} disabled={state() === "checking"}>
        Check server
      </button>
      <p role="status">{probeText[state()]}</p>
    </>
  );
}

const Router = createRouter({
  routes: [
    { path: "/", component: Console },
    { path: "/settings/:section?", component: () => <h1>Settings</h1> },
    { path: "/stats", component: () => <h1>Statistics</h1> },
    { path: "/login", component: Login },
    { path: "*404", component: () => <h1>Page unavailable</h1> },
  ],
});

/** Sends signed-out visitors to /login and remembers where they were going. */
function Shell(props: { children?: JSX.Element }) {
  const location = useLocation();
  const navigate = useNavigate();
  const [checked, setChecked] = createSignal(false);
  onSettled(() => {
    void loadSession()
      .then((signedIn) => {
        if (!signedIn && location.pathname !== "/login") {
          const next = location.pathname + location.search;
          navigate(`/login?next=${encodeURIComponent(next)}`, { replace: true });
        }
      })
      .catch(() => undefined)
      .finally(() => setChecked(true));
  });

  return (
    <>
      {location.pathname === "/login" ? (
        props.children
      ) : (
        checked() &&
        session() && (
          <>
            <header class="app-header">
              <a class="wordmark" href="/">rTorrent</a>
              <nav aria-label="Console">
                <a href="/settings/general">Settings</a>
                <a href="/stats">Statistics</a>
              </nav>
            </header>
            <main class="app-main">{props.children}</main>
          </>
        )
      )}
    </>
  );
}

export function App() {
  return <Router>{(props) => <Shell>{props.children}</Shell>}</Router>;
}
