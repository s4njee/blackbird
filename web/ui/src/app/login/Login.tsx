import { Logo } from "../../components/Logo";
import { createSignal } from "solid-js";
import { useLocation, useNavigate } from "@solidjs/router";
import { api, ApiError, rememberSession } from "../../lib/api";
import type { Session } from "../../lib/live/protocol";
import "./login.css";

/** Where to go after signing in: a same-site path from ?next=, else home. */
function nextPath(params: URLSearchParams): string {
  const next = params.get("next");
  return next && next.startsWith("/") && !next.startsWith("//") ? next : "/";
}

export function Login() {
  const navigate = useNavigate();
  const location = useLocation();
  // Read the router's location, which is current before the browser's is.
  const params = () => new URLSearchParams(location.search);
  const setup = () => params().get("setup");
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    const form = new FormData(event.currentTarget as HTMLFormElement);
    const username = String(form.get("username") ?? "");
    const password = String(form.get("password") ?? "");
    setBusy(true);
    setError("");
    try {
      const token = setup();
      const session = await api<Session>(token ? "setup" : "session", {
        method: "POST",
        body: token ? { token, username, password } : { username, password },
      });
      rememberSession(session);
      navigate(nextPath(params()), { replace: true });
    } catch (failure) {
      setError(failure instanceof ApiError ? failure.message : "The server can't be reached.");
    } finally {
      setBusy(false);
    }
  }

  return (
    <div class="login">
      <form class="login-card" onSubmit={submit} aria-labelledby="login-title" novalidate>
        <div class="login-brand">
          <Logo class="logo-mark" size={22} />
          <span class="login-wordmark">Blackbird</span>
        </div>
        <h1 id="login-title" class="login-title">
          {setup() ? "Create the first account" : "Sign in"}
        </h1>
        <label class="login-field">
          <span>User name</span>
          <input name="username" autocomplete="username" autocapitalize="none" spellcheck={false} required />
        </label>
        <label class="login-field">
          <span>Password</span>
          <input
            name="password"
            type="password"
            autocomplete={setup() ? "new-password" : "current-password"}
            required
          />
        </label>
        {setup() && <p class="login-hint">At least 8 characters. You can add more users later with rstorrent-web user add.</p>}
        {error() && (
          <p class="login-error" role="alert">
            {error()}
          </p>
        )}
        <button class="login-submit" type="submit" disabled={busy()}>
          {busy() ? "Signing in…" : setup() ? "Create account" : "Sign in"}
        </button>
      </form>
    </div>
  );
}
