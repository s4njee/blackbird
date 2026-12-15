# Disk space warnings

Blackbird can warn before a download filesystem runs out of space. Warnings are read-only. They don't pause torrents, change the queue or move data.

On **web**, an administrator can enable and configure warnings under **Settings → Disk space**. The server checks about once a minute, even with the browser closed. Signed-in users see a banner for low filesystems, and **System Log** records warnings and recoveries. A browser that is open and has notifications enabled can also notify when it sees a filesystem go from healthy to low.

On **desktop**, use **Settings → Notifications → Disk space warnings**. The enable switch applies to the app. The thresholds and folders belong to the selected server profile, and the app checks connected profiles in the background too. Warnings appear in the status bar and can send a system notification. The default is 10% free, matching the previous 90% full warning.

## Choose locations and thresholds

1. Set a minimum free percentage, a minimum number of GiB, or both. A warning starts if either enabled threshold is crossed. Set one threshold to zero to turn it off.
2. Leave automatic monitoring on to check the usual download locations. These include the default folder, configured roots and folders used by unfinished torrents. Web also checks its configured incomplete folder, and desktop includes the local mounts in the selected profile's path mappings.
3. Add any other download folders you want to check. Turn off automatic monitoring to watch only your list. On web, additional folders must be inside `download_roots`. On desktop, enter paths as rTorrent sees them and [map remote folders](../desktop/) to local storage. RPC access alone cannot measure a remote filesystem.

Folders on the same filesystem share one warning within a web server or desktop profile. A filesystem must regain a little headroom before it can trigger a new warning. The settings page shows available space and when it was checked. If a folder is missing or not readable, it shows **Space could not be checked**, not zero free space.
