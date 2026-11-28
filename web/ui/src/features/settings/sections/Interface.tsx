import { createSignal, For } from "solid-js";
import { Button } from "../../../components/Button";
import { Checkbox } from "../../../components/Field";
import { toast } from "../../../components/Toast";
import { accentColors, accents, savedAccent, setAccent, type Accent } from "../../../lib/accent";
import { basePath } from "../../../lib/api";
import { commitPrefs, prefs, savePrefs } from "../../../lib/prefs";

/** The URL the browser opens for magnet links under the console's base. */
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

export function Interface() {
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });

  const accent = async (value: Accent) => {
    setBusy(true);
    try {
      await commitPrefs({ accent: accentColors[value] });
      setAccent(value);
    } catch {
      toast("error", "The accent could not be saved.");
    } finally {
      setBusy(false);
    }
  };

  const resetColumns = async () => {
    setBusy(true);
    try {
      await commitPrefs({ columns: [] });
      toast("info", "Table columns reset");
    } catch {
      toast("error", "Table columns could not be reset.");
    } finally {
      setBusy(false);
    }
  };

  const notifications = async (on: boolean) => {
    setBusy(true);
    try {
      if (on && (typeof Notification === "undefined" || await Notification.requestPermission() !== "granted")) {
        toast("warn", "Allow notifications in your browser to enable this setting.");
        await commitPrefs({ notifications: false });
      } else {
        await commitPrefs({ notifications: on });
      }
    } catch {
      toast("error", "Notification preferences could not be saved.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <section class="settings-section" aria-label="Interface preferences">
      <div class="settings-row">
        <p class="settings-label">Accent colour</p>
        <div class="settings-swatches" role="group" aria-label="Accent colour">
          <For each={accents}>
            {(name) => <Button class="settings-swatch" label={name[0].toUpperCase() + name.slice(1)}
              pressed={savedAccent(prefs().accent) === name} disabled={busy()} onClick={() => void accent(name)}>
              <span aria-hidden="true" ref={(node) => node.style.setProperty("--settings-swatch", accentColors[name])} />
              {name[0].toUpperCase() + name.slice(1)}
            </Button>}
          </For>
        </div>
      </div>
      <div class="settings-row">
        <p class="settings-label">Table columns</p>
        <Button disabled={busy()} onClick={() => void resetColumns()}>Reset columns</Button>
      </div>
      <div class="settings-row">
        <div>
          <p class="settings-label">Magnet links</p>
          <p class="settings-hint">Open magnet links from other sites in the Add torrent dialog.</p>
        </div>
        <Button onClick={registerMagnets}>Open magnet links here</Button>
      </div>
      <div class="settings-row">
        <p class="settings-label">Browser notifications</p>
        <Checkbox label="Notify on completion and errors" checked={prefs().notifications === true} disabled={busy()} onChange={(on) => void notifications(on)} />
      </div>
      <div class="settings-row">
        <div>
          <p class="settings-label">Removing torrents</p>
          <p class="settings-hint">Remove + data always asks.</p>
        </div>
        <Checkbox label="Ask before removing" checked={prefs().confirmRemove !== false} onChange={(on) => savePrefs({ confirmRemove: on })} />
      </div>
    </section>
  );
}
