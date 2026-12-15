import { createSignal, For, onSettled, Show } from "solid-js";
import { Button } from "../../../components/Button";
import { Modal } from "../../../components/Modal";
import { api, ApiError } from "../../../lib/api";
import type { MediaInfo } from "../../../lib/live/protocol";
import { copyText } from "../common";

export type MediaFile = { hash: string; index: number; name: string };

export const isMediaName = (name: string) => /\.(mkv|webm|mp4|m4v|mov|3gp|avi|ts|m2ts|mts|mpg|mpeg|wmv|asf|flv|mp3|m4a|aac|flac|wav|aif|aiff|ogg|oga|opus|ac3|eac3|dts|ape|amr|wv|tta|srt|ass|ssa|vtt)$/i.test(name);

function reportText(report: MediaInfo) {
  return [report.name, ...report.tracks.map((track) => [track.title, ...track.fields.map((f) => `${f.label}: ${f.value}`)].join("\n")), ...(report.truncated ? ["Additional streams omitted."] : [])].join("\n\n");
}

export function MediaInfoDialog(props: { file: MediaFile; onClose: () => void }) {
  const [report, setReport] = createSignal<MediaInfo | null>(null, { ownedWrite: true });
  const [error, setError] = createSignal("", { ownedWrite: true });
  onSettled(() => {
    const controller = new AbortController();
    void api<MediaInfo>(`torrents/${props.file.hash}/files/${props.file.index}/media-info`, { signal: controller.signal })
      .then(setReport)
      .catch((e: unknown) => {
        if (!controller.signal.aborted) setError(e instanceof ApiError ? e.message : "The server could not inspect this file.");
      });
    return () => controller.abort();
  });
  return (
    <Modal title="MediaInfo" width="add" onClose={props.onClose} footer={
      <>
        <Button onClick={props.onClose}>Done</Button>
        <Button disabled={!report()} onClick={() => { const data = report(); if (data) void copyText(reportText(data), "Media report"); }}>Copy report</Button>
      </>
    }>
      <div class="media-report">
        <p class="media-report-name" title={props.file.name}>{props.file.name}</p>
        <Show when={error()}><p role="alert">{error()}</p></Show>
        <Show when={!error() && !report()}><p role="status">Inspecting the file…</p></Show>
        <Show when={report()}>
          {(data) => <>
            <For each={data().tracks}>
              {(track) => <section class="media-report-track">
                <h3>{track.title}</h3>
                <dl><For each={track.fields}>{(field) => <><dt>{field.label}</dt><dd>{field.value}</dd></>}</For></dl>
              </section>}
            </For>
            <Show when={data().truncated}><p>Additional streams omitted.</p></Show>
          </>}
        </Show>
      </div>
    </Modal>
  );
}
