/**
 * A drag handle between two panes. It reports the size the user drags to;
 * the caller clamps and stores it. Arrow keys move it by 16px.
 */
export function Splitter(props: {
  label: string;
  orientation: "horizontal" | "vertical";
  value: number;
  min: number;
  max: number;
  /** +1 if dragging down/right grows the pane, -1 if it shrinks it. */
  direction: 1 | -1;
  onResize: (size: number) => void;
  onCommit?: (size: number) => void;
}) {
  const clamp = (n: number) => Math.round(Math.max(props.min, Math.min(props.max, n)));
  const down = (event: PointerEvent) => {
    const handle = event.currentTarget as HTMLElement;
    handle.setPointerCapture(event.pointerId);
    const start = props.orientation === "horizontal" ? event.clientY : event.clientX;
    const startValue = props.value;
    let last = startValue;
    const move = (e: PointerEvent) => {
      const now = props.orientation === "horizontal" ? e.clientY : e.clientX;
      last = clamp(startValue + (now - start) * props.direction);
      props.onResize(last);
    };
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      props.onCommit?.(last);
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    event.preventDefault();
  };
  const key = (event: KeyboardEvent) => {
    const grow = props.orientation === "horizontal" ? "ArrowUp" : "ArrowLeft";
    const shrink = props.orientation === "horizontal" ? "ArrowDown" : "ArrowRight";
    if (event.key !== grow && event.key !== shrink) return;
    event.preventDefault();
    const next = clamp(props.value + (event.key === grow ? -16 : 16) * props.direction);
    props.onResize(next);
    props.onCommit?.(next);
  };
  return (
    <div
      class={["splitter", `splitter-${props.orientation}`]}
      role="separator"
      tabindex={0}
      aria-label={props.label}
      aria-orientation={props.orientation}
      aria-valuenow={props.value}
      aria-valuemin={props.min}
      aria-valuemax={props.max}
      onPointerDown={down}
      onKeyDown={key}
    />
  );
}
