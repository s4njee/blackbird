import { Match, Switch } from "solid-js";
import { Button } from "../../components/Button";
import { view } from "../../lib/app";

/** Loading shimmer, the empty session, and a filter that matches nothing (E17.8). */
export function EmptyState(props: { kind: "loading" | "none" | "filtered" }) {
  return (
    <Switch>
      <Match when={props.kind === "loading"}>
        <div class="table-shimmer" aria-busy="true" aria-label="Loading torrents">
          {Array.from({ length: 8 }, (_, i) => (
            <div class={["shimmer-row", { "row-alt": i % 2 === 1 }]}>
              <span class="shimmer-bar shimmer-name" />
              <span class="shimmer-bar" />
              <span class="shimmer-bar" />
            </div>
          ))}
        </div>
      </Match>
      <Match when={props.kind === "none"}>
        <div class="table-empty">
          <p>No torrents yet</p>
          <div class="table-empty-actions">
            <Button variant="primary" icon="plus" disabled tip="Not available yet">Add torrent</Button>
            <Button icon="link" disabled tip="Not available yet">Add magnet</Button>
          </div>
        </div>
      </Match>
      <Match when={props.kind === "filtered"}>
        <div class="table-empty">
          <p>No torrents match this filter</p>
          <Button variant="ghost" onClick={() => view.setFilter({})}>Clear filters</Button>
        </div>
      </Match>
    </Switch>
  );
}
