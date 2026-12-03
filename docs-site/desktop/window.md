# The main window

The window has the source list down the left, then the toolbar, the torrent table, the detail pane and the status bar.

- **The source list** shows the server you're connected to, the **Library** (All torrents, Downloading, Seeding, Paused, Checking, Errors), your **labels** with their colours, and, when rtorrent runs on this computer, how full its downloads disk is. Downloading includes stalled torrents; Paused includes queued torrents and finished ones that are stopped. The tracker filters are under **Trackers** at the bottom: click the heading to show them. Drop torrents on a label to give them that label.
- **The toolbar** shows the current view and the server, then Add, Resume, Pause and Remove for the selected torrents, **Limits off/on** (alternative speed limits, Ctrl+L), the total download and upload rates (click them to set global limits), the filter box, the **⋯** menu (magnet links, moving torrents in the queue, Settings, Connection, pause or resume everything) and the inspector button (Ctrl+I). On macOS the shortcuts use Cmd.
- **The status bar** shows the connection (how the app reaches rtorrent and the round-trip time; click it to change the connection), how many torrents the filters show, DHT nodes, the listening port (with "open" once a peer has connected in) and the session's upload ratio.
- **The table** stays smooth with tens of thousands of torrents. Sort by clicking a header; Settings can reset the columns.
- **The detail pane** has General (with the piece map, availability and a speed chart), Peers, Files (a tree with priorities), Trackers and Log tabs.
- **Adding**: the Add button, dropping `.torrent` files on the window, or a magnet link opened from your browser (the app registers itself for `magnet:` links and `.torrent` files). A second launch hands its links to the running window.
- **Keyboard**: Tab and Shift+Tab move between the toolbar, search, sidebar, table and detail tabs; Enter or Space activates.
