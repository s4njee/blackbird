# Notifications and the tray

The desktop app notifies you through the system's notifications. Choose which in Preferences › Notifications:

- **A download finishes**: its name, size and where it ended up (after [move on complete](../automation/move-on-complete)), with **Show in folder** and **Copy path** buttons where your desktop's notifications have buttons (KDE and GNOME do). Several at once make one notification.
- **A torrent errors**, with rtorrent's message.
- **All of a torrent's trackers stop working**.
- **[Disk space runs low](../automation/disk-space)** on a monitored download filesystem. Choose the free-space thresholds and locations for each server profile.
- **The connection to a server drops**.

Each can be turned off, and a sound added. [Servers in the background](./#several-servers) notify too, with the server's name. Torrent change notifications wait for the initial sync. Disk warnings can appear on the first check so you can see locations that are already low.

On Linux it also shows a tray icon (StatusNotifierItem) with the current rates in its tooltip (Preferences › General can leave them out).

- **Click the icon** for a popover by it: the server and whether it's connected, the rates and their last minutes, the four busiest torrents with their progress and time left, the alternative-limits switch, **Pause all** and **Open Blackbird**. Click elsewhere or press Escape to close it. The popover needs a desktop that lets apps place such panels: KDE Plasma and other wlroots-style Wayland desktops, or any X11 desktop. On GNOME (Wayland), clicking the icon opens the window instead, and the menu has the same information.
- **Right-click it** for the menu: the rates and the busiest torrents, **Show Blackbird**, **Pause all**, **Resume all**, a check for the **Alternative speed limits**, and **Quit**. Closing the window quits the app, unless **Keep running in the tray when the window closes** is on: then the window is minimised and the tray brings it back. rtorrent keeps running either way.
