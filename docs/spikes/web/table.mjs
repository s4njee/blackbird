import { createRenderEffect, createRoot, createSignal, createStore, flush } from "solid-js";

const rowHeight = 30;
const poolSize = 44;
const churn = 2500;
const numericColumns = 12;
const table = document.querySelector("#table");
const track = document.querySelector("#track");
const frame = () => new Promise(requestAnimationFrame);

function makeObjectStore(count) {
  const [store, setStore] = createStore({
    rows: Array.from({ length: count }, (_, i) => ({
      value: Array.from({ length: numericColumns }, (_, col) => i + col),
    })),
  });
  return {
    read: (id) => Array.from(store.rows[id].value),
    value: (id) => store.rows[id].value[0],
    apply(first, next) {
      setStore((draft) => {
        for (let row = 0; row < churn; row++) {
          const id = (first + row) % count;
          for (let col = 0; col < 3; col++) draft.rows[id].value[col] = next + id + col;
        }
      });
    },
  };
}

function makeColumnStore(count) {
  const columns = Array.from({ length: numericColumns }, (_, col) => Float64Array.from({ length: count }, (_, i) => i + col));
  const versions = Array.from({ length: count }, () => createSignal(0));
  return {
    read(id) {
      versions[id][0]();
      return columns.map((column) => column[id]);
    },
    value: (id) => columns[0][id],
    apply(first, next) {
      for (let row = 0; row < churn; row++) {
        const id = (first + row) % count;
        for (let col = 0; col < 3; col++) columns[col][id] = next + id + col;
        versions[id][1](next);
      }
    },
  };
}

function init(mode, count) {
  const store = mode === "objects" ? makeObjectStore(count) : makeColumnStore(count);
  const names = Array.from({ length: count }, (_, id) => `rTorrent fixture ${id} archive.tar.xz`);
  const [first, setFirst] = createSignal(0);
  const [view, setView] = createSignal(Int32Array.from({ length: count }, (_, id) => id));
  track.style.height = `${rowHeight * count}px`;
  for (let slot = 0; slot < poolSize; slot++) {
    const row = document.createElement("div");
    row.className = "row";
    const cells = Array.from({ length: numericColumns + 1 }, () => row.appendChild(document.createElement("div")));
    track.append(row);
    createRenderEffect(
      () => {
        const index = first() + slot;
        const id = view()[index];
        return id === undefined ? null : { index, id, values: store.read(id) };
      },
      (next) => {
        row.hidden = next === null;
        if (next === null) return;
        row.style.transform = `translateY(${next.index * rowHeight}px)`;
        cells[0].textContent = names[next.id];
        for (let col = 0; col < next.values.length; col++) cells[col + 1].textContent = next.values[col];
      },
    );
  }
  return { store, setFirst, setView };
}

function percentile(values, p) {
  const sorted = [...values].sort((a, b) => a - b);
  return Number(sorted[Math.ceil(p * sorted.length) - 1].toFixed(3));
}

window.measureTable = async (mode, count) => {
  const start = performance.now();
  const { store, setFirst, setView } = createRoot(() => init(mode, count));
  // A mounted client retains the store while it waits for future deltas.
  window.tableState = { store, setFirst, setView };
  const initializeMs = performance.now() - start;
  let previous = await frame();
  const until = previous + 5100;
  let nextDelta = previous + 100;
  let ticks = 0;
  const work = [];
  const frames = [];
  const apply = [];
  const longTasks = [];
  const hasLongTasks = PerformanceObserver.supportedEntryTypes.includes("longtask");
  const observer = hasLongTasks ? new PerformanceObserver((list) => {
    for (const entry of list.getEntries()) longTasks.push(entry.duration);
  }) : null;
  observer?.observe({ type: "longtask" });
  while (previous < until) {
    const t = await frame();
    const workStart = performance.now();
    if (t >= nextDelta) {
      store.apply(ticks * churn, ++ticks);
      flush();
      apply.push(performance.now() - workStart);
      nextDelta += 1000;
    }
    table.scrollTop = (table.scrollTop + rowHeight * 3) % (count * rowHeight - table.clientHeight);
    setFirst(Math.floor(table.scrollTop / rowHeight));
    flush();
    // Reading geometry includes the synchronous layout needed for this frame.
    track.getBoundingClientRect();
    work.push(performance.now() - workStart);
    frames.push(t - previous);
    previous = t;
  }
  observer?.disconnect();

  const filterStart = performance.now();
  const filtered = [];
  for (let id = 0; id < count; id++) {
    if (id % 3 !== 0) filtered.push([id, store.value(id)]);
  }
  filtered.sort((a, b) => b[1] - a[1]);
  setView(Int32Array.from(filtered, ([id]) => id));
  flush();
  await frame();
  await frame();
  return {
    mode, count, initializeMs, updates: ticks,
    scrollWorkP95: percentile(work, 0.95), scrollWorkP99: percentile(work, 0.99),
    rafP95: percentile(frames, 0.95), rafP99: percentile(frames, 0.99),
    deltaP95: percentile(apply, 0.95), filterPaintMs: performance.now() - filterStart,
    longestObservedTask: hasLongTasks ? Math.max(0, ...longTasks) : null,
    maximumFrameWork: Math.max(...work),
  };
};
