import { Button } from "../../components/Button";
import { Checkbox } from "../../components/Field";
import { toast } from "../../components/Toast";
import { basePath } from "../../lib/api";
import { prefs, savePrefs } from "../../lib/prefs";
import { StatusBar } from "../statusbar/StatusBar";

/** The URL the browser opens for magnet links: /add?uri=%s under the console's base. */
export function magnetHandlerUrl(origin = location.origin): string {
  return `${origin}${basePath()}add?uri=%s`;
}

function registerMagnets() {
  try {
    navigator.registerProtocolHandler("magnet", magnetHandlerUrl());
    toast("info", "Your browser will ask to open magnet links here");
  } catch (error) {
    toast("error", `The browser refused: ${error instanceof Error ? error.message : String(error)}`);
  }
}

/** Settings › Interface (E19.9); the other sections arrive with E21. */
export function SettingsPage() {
  return (
    <div class="page">
      <div class="page-body">
        <h1>Settings</h1>
        <section class="settings-section" aria-labelledby="settings-interface">
          <h2 id="settings-interface">Interface</h2>
          <div class="settings-row">
            <div>
              <p class="settings-label">Magnet links</p>
              <p class="settings-hint">Open magnet links from other sites in this console's Add torrent dialog.</p>
            </div>
            <Button onClick={registerMagnets}>Open magnet links here</Button>
          </div>
          <div class="settings-row">
            <div>
              <p class="settings-label">Removing torrents</p>
              <p class="settings-hint">Remove + data always asks.</p>
            </div>
            <Checkbox label="Ask before removing" checked={prefs().confirmRemove !== false} onChange={(on) => savePrefs({ confirmRemove: on })} />
          </div>
        </section>
        <p>The other settings arrive in a later update.</p>
      </div>
      <StatusBar />
    </div>
  );
}

export function StatsPage() {
  return (
    <div class="page">
      <div class="page-body">
        <h1>Statistics</h1>
        <p>Statistics arrive in a later update.</p>
      </div>
      <StatusBar />
    </div>
  );
}

export function NotFound() {
  return (
    <div class="page">
      <div class="page-body">
        <h1>Page unavailable</h1>
      </div>
    </div>
  );
}
