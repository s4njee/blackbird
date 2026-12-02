# Move on complete

Settings › Directories › **Move completed to** moves each finished download to a folder of your choice, such as `/downloads/completed/{label}`, where `{label}` becomes the torrent's label. Leave it empty to keep downloads where they are.

**rtorrent does the move itself**, so it happens even when no Blackbird is running: Blackbird installs the rule into rtorrent and keeps it there. When a download finishes, rtorrent stops it, moves the file or folder with `mv`, points the torrent at the new place, and starts it seeding again.

- If something of the same name is already in the destination, nothing moves and the torrent keeps seeding where it was; its log says why.
- A torrent you stopped stays stopped after the move.
- The move only works inside folders rtorrent can write to.

With your own rtorrent, add the lines from Settings › Advanced to its config to keep the rule across rtorrent restarts. The details: [automation spec](https://github.com/s4njee/blackbird/blob/main/docs/spec/automation.md#move-on-complete-e261).
