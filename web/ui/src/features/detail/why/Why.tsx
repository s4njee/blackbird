import { A } from "../../../lib/links";
import { createEffect, createSignal, For, onSettled, Show } from "solid-js";
import { Button } from "../../../components/Button";
import { act, actionsAvailable } from "../../../lib/actions";
import { api, ApiError } from "../../../lib/api";
import { showDetailTab } from "../../../lib/app";
import { openDialog } from "../../../lib/dialogs";
import type { DetailTab, Why, WhyAnswer } from "../../../lib/live/protocol";
import { savePrefs } from "../../../lib/prefs";

/** How often the answers refresh while the tab is open. */
export const whyEvery = 3000;

type Action = NonNullable<WhyAnswer["action"]>;

const severityLabel: Record<WhyAnswer["severity"], string> = {
  blocking: "Blocking",
  warning: "Warning",
  info: "Info",
  ok: "OK",
};

const actionLabel: Record<Action, string> = {
  start: "Start",
  force_start: "Force start",
  recheck: "Force recheck",
  trackers: "Open Trackers",
  bandwidth: "Bandwidth settings",
  files: "Open Files",
  move: "Move data…",
};

function openTab(tab: DetailTab) {
  showDetailTab(tab);
  savePrefs({ detailTab: tab });
}

/** Why? tab (E30.3): what is holding the torrent back, most important first, each with its fix. */
export function WhyTab(props: { hash: string }) {
  const [why, setWhy] = createSignal<Why | null>(null, { ownedWrite: true });
  const [failed, setFailed] = createSignal("", { ownedWrite: true });
  let generation = 0;
  const load = (hash: string) => {
    const mine = ++generation;
    api<Why>(`torrents/${hash}/why`)
      .then((result) => {
        if (mine !== generation || hash !== props.hash) return;
        setWhy(result);
        setFailed("");
      })
      .catch((error: unknown) => {
        if (mine !== generation || hash !== props.hash) return;
        setFailed(error instanceof ApiError ? error.message : "The server can't be reached.");
      });
  };
  createEffect(
    () => props.hash,
    (hash) => {
      setWhy(null);
      setFailed("");
      load(hash);
    },
  );
  onSettled(() => {
    const tick = setInterval(() => load(props.hash), whyEvery);
    return () => clearInterval(tick);
  });
  const run = async (action: Action) => {
    switch (action) {
      case "start":
      case "force_start":
      case "recheck":
        await act(action, {}, { hashes: [props.hash] });
        load(props.hash);
        return;
      case "trackers":
      case "files":
        openTab(action);
        return;
      case "move":
        openDialog({ kind: "move" });
        return;
    }
  };
  const answers = () => (why()?.hash === props.hash ? why()!.answers : null);
  return (
    <div class="why">
      <Show when={answers()} fallback={<p class="detail-empty detail-overlay">{failed() || "Loading…"}</p>}>
        {(list) => (
          <ul class="why-list" aria-label="Why isn't it downloading?">
            <For each={list()} keyed={(a) => a.code + a.message}>
              {(answer) => (
                <li class={["why-answer", `why-${answer().severity}`]}>
                  <span class="why-severity">{severityLabel[answer().severity]}</span>
                  <p class="why-message">{answer().message}</p>
                  <Show when={answer().action}>
                    {(action) =>
                      action() === "bandwidth" ? (
                        <A class="button button-secondary button-compact why-fix" href="/settings/bandwidth">
                          {actionLabel.bandwidth}
                        </A>
                      ) : (
                        <Button compact class="why-fix" disabled={["start", "force_start", "recheck", "move"].includes(action()) && !actionsAvailable()} onClick={() => void run(action())}>
                          {actionLabel[action()]}
                        </Button>
                      )
                    }
                  </Show>
                </li>
              )}
            </For>
          </ul>
        )}
      </Show>
      <Show when={answers() && failed()}>
        <p class="why-stale" role="status">
          Not updating: {failed()}
        </p>
      </Show>
    </div>
  );
}
