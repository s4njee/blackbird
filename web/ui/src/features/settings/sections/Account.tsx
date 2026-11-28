import { useNavigate } from "@solidjs/router";
import { createSignal, For, onSettled } from "solid-js";
import { Button } from "../../../components/Button";
import { Input } from "../../../components/Field";
import { api, rememberSession, session } from "../../../lib/api";
import { stopConsole } from "../../../lib/app";
import type { Session, SessionInfo, SessionList } from "../../../lib/live/protocol";

export function Account() {
  const navigate = useNavigate();
  const [devices, setDevices] = createSignal<SessionInfo[] | undefined>(undefined, { ownedWrite: true });
  const [current, setCurrent] = createSignal("", { ownedWrite: true });
  const [next, setNext] = createSignal("", { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const [message, setMessage] = createSignal("", { ownedWrite: true });
  const [error, setError] = createSignal("", { ownedWrite: true });

  const load = async () => setDevices((await api<SessionList>("sessions")).sessions);
  const showError = (e: unknown) => setError(e instanceof Error ? e.message : "The account could not be updated.");
  onSettled(() => { void load().catch(showError); });

  const change = async () => {
    setBusy(true);
    setMessage("");
    setError("");
    try {
      const updated = await api<Session>("password", { method: "POST", body: { current: current(), new: next() } });
      rememberSession(updated);
      setCurrent("");
      setNext("");
      setMessage("Password changed. Other sessions have ended.");
      await load();
    } catch (failure) {
      showError(failure);
    } finally {
      setBusy(false);
    }
  };

  const revoke = async (device: SessionInfo) => {
    setBusy(true);
    setMessage("");
    setError("");
    try {
      await api(`sessions/${encodeURIComponent(device.key)}`, { method: "DELETE" });
      if (device.current) {
        stopConsole();
        rememberSession(null);
        navigate("/login", { replace: true });
      } else {
        setDevices((list) => list?.filter((item) => item.key !== device.key));
        setMessage("Session revoked.");
      }
    } catch (failure) {
      showError(failure);
    } finally {
      setBusy(false);
    }
  };

  return (
    <section class="settings-subsection" aria-labelledby="account-heading">
      <h3 id="account-heading">Account</h3>
      <p>Signed in as {session()?.user.name}.</p>
      <fieldset disabled={busy()}>
        <Input label="Current password" type="password" autocomplete="current-password" value={current()} onInput={setCurrent} />
        <Input label="New password" type="password" autocomplete="new-password" value={next()} onInput={setNext} />
        <div><Button disabled={!current() || !next()} onClick={() => void change()}>Change password</Button></div>
      </fieldset>
      <h3>Sessions</h3>
      {devices()?.length ? (
        <ul class="settings-sessions">
          <For each={devices() ?? []} keyed={(device) => device.key}>
            {(device) => (
              <li>
                <div class="settings-session">
                  <strong>{device().current ? "Current session" : device().address || "Browser session"}</strong>
                  <span class="settings-hint">{device().agent}</span>
                  <span class="settings-hint">Last seen {new Date(device().lastSeen * 1000).toLocaleString()}</span>
                </div>
                <Button disabled={busy()} onClick={() => void revoke(device())}>{device().current ? "Sign out" : "Revoke session"}</Button>
              </li>
            )}
          </For>
        </ul>
      ) : <p>{devices() ? "No browser sessions." : "Reading sessions…"}</p>}
      {message() && <p role="status">{message()}</p>}
      {error() && <p class="settings-failure" role="alert">{error()}</p>}
    </section>
  );
}
