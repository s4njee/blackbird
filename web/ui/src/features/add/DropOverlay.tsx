import { createSignal, onSettled } from "solid-js";
import { Portal } from "@solidjs/web";
import { openAdd } from "../../lib/dialogs";

const hasFiles = (e: DragEvent) => !!e.dataTransfer?.types.includes("Files");

/** Dropping .torrent files anywhere opens Add torrent with them queued (E19.8). */
export function DropOverlay() {
  const [shown, setShown] = createSignal(false, { ownedWrite: true });
  onSettled(() => {
    let depth = 0;
    const enter = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      depth++;
      setShown(true);
    };
    const over = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = "copy";
    };
    const leave = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      depth = Math.max(0, depth - 1);
      if (depth === 0) setShown(false);
    };
    const drop = (e: DragEvent) => {
      depth = 0;
      setShown(false);
      if (!hasFiles(e)) return;
      e.preventDefault();
      const files = Array.from(e.dataTransfer?.files ?? []);
      if (files.length) openAdd({ files, mode: "file" });
    };
    window.addEventListener("dragenter", enter);
    window.addEventListener("dragover", over);
    window.addEventListener("dragleave", leave);
    window.addEventListener("drop", drop);
    return () => {
      window.removeEventListener("dragenter", enter);
      window.removeEventListener("dragover", over);
      window.removeEventListener("dragleave", leave);
      window.removeEventListener("drop", drop);
    };
  });
  return (
    <>
      {shown() && (
        <Portal mount={document.body}>
          <div class="drop-overlay" aria-hidden="true">
            Drop .torrent files to add them
          </div>
        </Portal>
      )}
    </>
  );
}
