# RSS subscriptions

Use **Settings → RSS** on the web console or desktop app to subscribe to RSS or Atom torrent feeds. No rTorrent plugin or CLI configuration is needed. On web, subscriptions are managed by an administrator and the server checks them while it can reach rTorrent, even with the browser closed. On desktop, subscriptions belong to the selected server profile and run while the app is open and that profile is connected. Configure a given feed on one surface per daemon to avoid competing imports.

1. Add a subscription and enter its name, HTTP or HTTPS feed URL and check interval. The default is 15 minutes and the minimum is five minutes.
2. Add a download rule. In **Words in title** mode, all included words must occur in the title and any excluded word disqualifies it. **Regular expression** mode uses separate include and optional exclude patterns. Both modes are case-insensitive by default. If more than one enabled rule matches, the first one wins.
3. Set an optional download destination, label and tags. Use an absolute path as seen by rTorrent for the destination. The web server applies its usual download-root restrictions. Turn off **Start matching torrents** if you want them added stopped.
4. Select **Preview matches** to test the feed and its rules. A preview fetches the feed, but does not fetch attachments, save the subscription or add torrents.
5. Enable automatic downloads and save. By default the first successful check records existing entries without downloading them. To import the current matches too, select **Download existing matches on the first check** before enabling. Changing the feed URL starts a new baseline.

Blackbird accepts magnet links and validates `.torrent` attachments before adding them. Starts respect [the download queue](./queue) and [transfer scheduler](./transfer-scheduler). Recent download activity shows imports, duplicates and failures. Blackbird remembers processed entries across restarts and avoids adding a torrent that it has already imported recently or that rTorrent already knows about. A temporary fetch or add failure can be retried on a later check.

Feed URLs can contain private tracker passkeys. Restrict access to Blackbird's settings and backups accordingly. Requests to private network addresses are blocked by default. For a trusted private feed, desktop can opt in per subscription. On web, an operator can enable `[fetch] allow_private` in the server configuration. That setting also affects other server-side URL fetches.
