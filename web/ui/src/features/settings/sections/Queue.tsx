import { live } from "../../../lib/app";

export function Queue() {
  const owner = () => live.global()?.queueLease;
  return (
    <p class="settings-hint" role="status">
      {owner() ? `Queue lease held by ${owner()}` : "No client holds the queue lease."}
    </p>
  );
}
