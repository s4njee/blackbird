import { StatusBar } from "../statusbar/StatusBar";

/** Settings and statistics routes; their contents arrive with E21 and E22. */
export function SettingsPage() {
  return (
    <div class="page">
      <div class="page-body">
        <h1>Settings</h1>
        <p>Settings arrive in a later update.</p>
      </div>
      <StatusBar />
    </div>
  );
}

export function StatsPage() {
  return (
    <div class="page">
      <div class="page-body">
        <h1>Statistics</h1>
        <p>Statistics arrive in a later update.</p>
      </div>
      <StatusBar />
    </div>
  );
}

export function NotFound() {
  return (
    <div class="page">
      <div class="page-body">
        <h1>Page unavailable</h1>
      </div>
    </div>
  );
}
