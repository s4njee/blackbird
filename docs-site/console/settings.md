# Settings

![Settings, Bandwidth section](/shots/settings-bandwidth.png)

Open **Settings** with the gear in the top bar. Each field shows the rtorrent command it sets, and each save reports what worked. Most settings live in rtorrent itself; Blackbird keeps the rest. The [settings reference](../reference/settings) lists every one.

| Section | Holds |
|---|---|
| General | Your password and your signed-in devices, which you can sign out |
| Connection | Listening port, encryption, DHT, peer exchange, peer and upload limits |
| Bandwidth | Global speed limits, the alternative limits and their schedule |
| Queue | The [download queue](../automation/queue) |
| Seeding | [Share limits](../automation/share-limits) and rtorrent's [seeding ratio](../automation/seeding-ratio) |
| Directories | The default folder, the [incomplete folder](../automation/incomplete-folder), [moving finished downloads](../automation/move-on-complete) and [watched folders](../automation/watched-folders) |
| Labels | Each label's colour, folder and incomplete folder, and your tags |
| Interface | The accent colour, notifications, and whether to ask before removing |
| Disk space | [Low-space thresholds and monitored download locations](../automation/disk-space) |
| Advanced | Every value, polling intervals, and the configuration as `.rtorrent.rc` lines to copy |

With the rtorrent Blackbird runs, settings are saved and restored when it restarts. With your own rtorrent, copy the lines from Advanced into its config file to keep them.
