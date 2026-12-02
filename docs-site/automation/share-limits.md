# Share limits

Share limits stop or remove a torrent once it has seeded enough. Set them for everything (Settings › Seeding), per label (Settings › Seeding, by label) or for one torrent (**Share limits…** in the row menu).

| Limit | Reached when |
|---|---|
| Ratio | uploaded ÷ downloaded reaches the number (2.0 = shared twice what you downloaded) |
| Seeding time | the torrent has seeded this long since it finished |
| Inactive time | the torrent hasn't uploaded or downloaded anything for this long while seeding |

When a limit is reached, the **action** runs once: **stop** (the default), **remove** (keep the data), or **remove with data** (delete it too, into the trash folder if you set one).

## Which limit applies

Each limit comes from the most specific place that sets it: the torrent, then its label, then the global setting. "No limit" at a level overrides a wider one. The torrent's General tab and the **Share limit** column show the limit in force and where it comes from.

A **minimum seeding time** (Settings › Seeding) protects private-tracker rules: no limit acts on a torrent that has seeded less than that.

## Good to know

- Limits only act on seeding torrents (started and complete). A torrent a limit stopped keeps seeding if you start it again, until you raise the limit or it finishes again.
- The global ratio is rtorrent's own [seeding ratio](./seeding-ratio), so it holds even while Blackbird isn't running. Torrent and label ratios, seeding time and inactivity are enforced by the web console's server, so they need it running.
- Inactivity is measured by the server, so restarting it restarts that count.
- Each action is written to the torrent's log ("Share limit reached: ratio 2.00 ≥ 2.00 (label "tv"); stopped.") and to the notifications.

The rules in full: [share limits spec](https://github.com/s4njee/blackbird/blob/main/docs/spec/share-limits.md).
