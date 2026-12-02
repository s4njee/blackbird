# Seeding ratio

rtorrent has its own rule to stop torrents that have shared enough, its **seeding ratio group**. Blackbird turns it on and sets it in Settings › Seeding:

| Setting | Means |
|---|---|
| Stop seeding at ratio | Turns the rule on |
| …once the ratio reaches | The ratio to reach, in percent (200% is a ratio of 2.0) |
| …and it has uploaded | And the torrent has uploaded at least this much |
| Or once the ratio passes | Stop at this ratio whatever it uploaded (0: no maximum) |

rtorrent checks every minute and stops and closes each seeding torrent past the rule, **even when Blackbird isn't running**. A torrent it stopped is marked to be left alone, so starting it again keeps it seeding.

This is the global ratio for [share limits](./share-limits); per-label and per-torrent ratios, and the remove actions, are enforced by Blackbird. With your own rtorrent, the setting lasts until rtorrent restarts unless its config file includes the lines from Settings › Advanced.
