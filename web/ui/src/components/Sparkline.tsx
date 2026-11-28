/**
 * Polyline points for values drawn left to right across width × height,
 * scaled to max (or the largest value). The design's sparkline uses a
 * 340 × 44 viewBox stretched to 170 × 26.
 */
export function sparklinePoints(values: readonly number[], width: number, height: number, max?: number): string {
  if (values.length === 0) return "";
  const top = Math.max(max ?? 0, ...values, 1);
  const step = values.length > 1 ? width / (values.length - 1) : 0;
  return values
    .map((v, i) => `${(i * step).toFixed(1)},${(height - (Math.max(0, v) / top) * (height - 2) - 1).toFixed(1)}`)
    .join(" ");
}

export function Sparkline(props: { down: readonly number[]; up: readonly number[]; label: string }) {
  const max = () => Math.max(1, ...props.down, ...props.up);
  return (
    <svg class="sparkline" viewBox="0 0 340 44" preserveAspectRatio="none" role="img" aria-label={props.label}>
      <polyline class="sparkline-down" points={sparklinePoints(props.down, 340, 44, max())} />
      <polyline class="sparkline-up" points={sparklinePoints(props.up, 340, 44, max())} />
    </svg>
  );
}
