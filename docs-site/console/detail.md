# The detail panel

![The General tab of the detail panel](/shots/detail-general.png)

![The Files tab](/shots/detail-files.png)

![The Why? tab explaining an errored torrent](/shots/detail-why.png)

Select a torrent to see its details below the list (Ctrl+J shows or hides the panel).

| Tab | Shows |
|---|---|
| General | Sizes, progress, ratio, rates, the swarm, where it's saved, when it was added and finished, and the .torrent's comment and creator. Its share limits too |
| Files | The file tree with progress per file. Set priorities, download a finished file, or inspect media metadata |
| Peers | Connected peers: address, client, progress, rates and flags |
| Trackers | Each tracker's status, peers it reported and last announce. Add or remove trackers |
| Transfer | Download and upload over the last minutes |
| Pieces | The piece map: which pieces you have, and how many peers have each |
| Why? | What's holding the torrent back, most important first, with the fix as a button |

## Inspect a media file

On web or desktop, right-click a completed file in **Files** and choose **MediaInfo**. On web, common media types also have an info button on the file row. On desktop, select the file to find **MediaInfo** at the bottom of the tab.

The report shows the container, duration and video, audio and subtitle streams. Depending on the format, it includes details like resolution, frame rate, codec, audio channels and track language. **Copy report** copies those details without the local storage path. The file is read in place. Blackbird does not download, transcode or modify it.

MediaInfo uses `ffprobe` from FFmpeg 6.1 or newer. The official web container includes it. For other installs, make `ffprobe` available to the Blackbird web service or desktop app. The web server must be able to read the file under a configured `download_roots` directory. Desktop needs local storage or a [path mapping for the server](../desktop/). An RPC-only connection is not enough.

## The Why? tab

When a torrent isn't doing what you expect, the Why? tab explains it: stopped, waiting in the queue, no peers, every tracker failing, a disk error (as in the picture above: rtorrent ran out of space), a share limit reached, missing files. Each answer says whether it's blocking or only slowing things down, and offers the fix where there is one: Start, Recheck, raise a limit.
