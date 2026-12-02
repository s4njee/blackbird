# The detail panel

![The General tab of the detail panel](/shots/detail-general.png)

![The Files tab](/shots/detail-files.png)

![The Why? tab explaining an errored torrent](/shots/detail-why.png)

Select a torrent to see its details below the list (Ctrl+J shows or hides the panel).

| Tab | Shows |
|---|---|
| General | Sizes, progress, ratio, rates, the swarm, where it's saved, when it was added and finished, and the .torrent's comment and creator. Its share limits too |
| Files | The file tree with progress per file. Set priorities (skip, normal, high) and download a finished file to your computer |
| Peers | Connected peers: address, client, progress, rates and flags |
| Trackers | Each tracker's status, peers it reported and last announce. Add or remove trackers |
| Transfer | Download and upload over the last minutes |
| Pieces | The piece map: which pieces you have, and how many peers have each |
| Why? | What's holding the torrent back, most important first, with the fix as a button |

## The Why? tab

When a torrent isn't doing what you expect, the Why? tab explains it: stopped, waiting in the queue, no peers, every tracker failing, a disk error (as in the picture above: rtorrent ran out of space), a share limit reached, missing files. Each answer says whether it's blocking or only slowing things down, and offers the fix where there is one: Start, Recheck, raise a limit.
