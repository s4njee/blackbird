import { createMemo, createSignal, For, onSettled } from "solid-js";
import { Button } from "../../components/Button";
import { api } from "../../lib/api";
import { live } from "../../lib/app";
import type { Stats } from "../../lib/live/protocol";
import { bit } from "../../lib/live/store";
import { countFacets } from "../../lib/table/facets";
import { StatusBar } from "../statusbar/StatusBar";
import { StatisticsNav } from "./Activity";
import { Storage } from "./Storage";
import { Throughput } from "./Throughput";
import { statCards } from "./model";
import "./stats.css";

export function StatsPage() {
  const [summary, setSummary] = createSignal<Stats | undefined>(undefined, { ownedWrite: true });
  const [problem, setProblem] = createSignal("", { ownedWrite: true });
  const [version, setVersion] = createSignal(0, { ownedWrite: true });
  const totals = createMemo(() => {
    live.store.rowsVersion();
    version();
    return countFacets(live.store, {}, false).status;
  });
  const cards = createMemo(() => statCards(live.global(), totals(), summary()));
  let active = false;
  const load = () => {
    void api<Stats>("stats").then((result) => {
      if (active) {
        setSummary(result);
        setProblem("");
      }
    }).catch((failure: unknown) => {
      if (active) setProblem(failure instanceof Error ? failure.message : "Disk usage could not be loaded.");
    });
  };
  onSettled(() => {
    active = true;
    load();
    const refresh = setInterval(load, 30_000);
    const unsubscribe = live.store.subscribe((event) => {
      if (event.type === "reset" || Array.from(event.changed.values()).some((mask) => mask & bit.status)) setVersion((value) => value + 1);
    });
    return () => { active = false; clearInterval(refresh); unsubscribe(); };
  });
  return (
    <div class="page">
      <div class="page-body stats-page">
        <div class="stats-dashboard">
          <StatisticsNav page="stats" />
          <h1>Statistics</h1>
          <dl class="stats-cards">
            <For each={cards()} keyed={(item) => item.label}>
              {(item) => <div class="stats-card">
                <dt>{item().label}</dt>
                <dd class={["stats-value", "num", item().tone && `stats-${item().tone}`]}>{item().value}</dd>
                <dd class="stats-detail">{item().detail}</dd>
              </div>}
            </For>
          </dl>
          <Throughput points={live.history()} />
          {summary() && <Storage stats={summary()!} />}
          {problem() && <p class="stats-problem" role="alert">{problem()} <Button onClick={load}>Retry</Button></p>}
        </div>
      </div>
      <StatusBar />
    </div>
  );
}
