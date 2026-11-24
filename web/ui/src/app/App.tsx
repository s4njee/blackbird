import { createSignal } from "solid-js";
import { createRouter } from "@solidjs/router";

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
    { path: "/login", component: () => <h1>Sign in</h1> },
    { path: "*404", component: () => <h1>Page unavailable</h1> },
  ],
});

export function App() {
  return (
    <Router>
      {(props) => (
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
      )}
    </Router>
  );
}
