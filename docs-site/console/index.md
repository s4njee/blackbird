# The torrent list

![The torrent list: the status, label and tracker filters on the left, the list with live rates, and the detail panel below](/shots/torrent-list.png)

The torrent list is the console's main view: every torrent rtorrent has, updated live, with the filters on the left and the detail panel below.

## Columns

Name, Size, Done, Status, Seeds/Peers, Down, Up, ETA, Ratio, Label and Added show by default; Tracker, Downloaded, Uploaded, Remaining, Save path, Completed on, Info hash, Queue #, Priority, Tags, Seeding time and Share limit can be added. Right-click a column header to choose which columns show, drag a header to move it, and drag its edge to resize it. Click a header to sort; click again to reverse. Your columns and sort are saved for your user.

**Done** is a bar coloured by state: blue while downloading, green when complete, grey when stopped. **Seeds/Peers** are the peers you're connected to, out of those the tracker reports. **ETA** is smoothed over the last few seconds, so it settles rather than jumping.

## Statuses

| Status | Means |
|---|---|
| Downloading | Started, incomplete, receiving data |
| Fetching metadata | A magnet link waiting for the torrent's details from peers |
| Stalled | Started and incomplete, but nothing has arrived for a minute: no reachable peer has the missing pieces |
| Seeding | Complete and sharing |
| Completed | Complete and stopped |
| Queued | Stopped, waiting its turn in the [download queue](../automation/queue) |
| Paused | Stopped and incomplete |
| Checking | rtorrent is verifying the data on disk |
| Errored | rtorrent reports a problem, or every tracker fails; the [Why? tab](./detail#the-why-tab) says what and how to fix it |

The sidebar groups them: **Stopped** holds Paused, Completed and Queued torrents, and **Completed**, **Active** and **Inactive** cut across the rest (see [Filters](./filters#status-groups)). The full rules are in the [status spec](https://github.com/s4njee/blackbird/blob/main/docs/spec/status.md).

## Selecting

Click a row to select it, Ctrl-click (⌘ on a Mac) to add one, and Shift-click to select a range. Ctrl+A selects every torrent shown. The toolbar's buttons act on the selection, and so does the row menu (right-click).

The list stays fast with tens of thousands of torrents: only the rows on screen are drawn, and the server sends only what changed each second.
