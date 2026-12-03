# Preferences

Open Preferences with Ctrl+, (Cmd+, on macOS) or from the **⋯** menu. Its tabs edit the running rtorrent and the app's own preferences. rtorrent's settings are shared with the web console: a limit set in one shows in the other.

| Tab | What's there |
|---|---|
| **General** | The tray (show it, rates in its tooltip, keep running in the tray when the window closes), the theme, compact rows, peer countries, and how the source list counts and groups |
| **Transfers** | The default save path and [move on complete](../automation/move-on-complete), starting torrents when added, confirming removals, the trash, moving `.torrent` files to the trash after adding, a **watch folder**, save paths per label, the [download queue](../automation/queue) and the [seeding ratio](../automation/seeding-ratio) |
| **Network** | Global and alternative speed limits (with a schedule), and rtorrent's port, peers, upload slots, encryption, DHT and peer exchange |
| **Servers** | Your saved connections: edit one, or add a server. Those set to connect at launch stay connected ([several servers](./#several-servers)) |
| **Notifications** | Which events notify you ([Notifications and the tray](./notifications)) |
| **Advanced** | How often the app polls rtorrent, the RPC timeout, the largest batch of commands sent at once, an RPC log file, and the keyboard shortcuts |

**Watch folder**: a folder on this computer. Every few seconds the app adds each `.torrent` file that appears there, with the Transfers options, then moves it to the trash (when "move `.torrent` files to the trash" is on) or renames it `.added`, so it's added once.

Per-torrent speed limits are in the table's context menu and work the same way as in the console.
