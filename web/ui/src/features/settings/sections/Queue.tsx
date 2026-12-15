import { live } from "../../../lib/app";

export function Queue() {
  const owner = () => live.global()?.queueLease?.split(":", 1)[0];
  return (
    <p class="settings-hint" role="status">
      {owner() === "web" ? "A web server is running the queue."
        : owner() === "desktop" ? "A desktop client is running the queue."
        : owner() ? "Another Blackbird client is running the queue."
        : "No client holds the queue lease."}
    </p>
  );
}
