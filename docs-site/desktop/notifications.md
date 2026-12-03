# Notifications and the tray

The desktop app notifies you when a torrent finishes or fails, through the system's notifications.

On Linux it also shows a tray icon (StatusNotifierItem) with the current rates in its tooltip (Preferences › General can leave them out).

- **Click the icon** for a popover by it: the server and whether it's connected, the rates and their last minutes, the four busiest torrents with their progress and time left, the alternative-limits switch, **Pause all** and **Open Blackbird**. Click elsewhere or press Escape to close it. The popover needs a desktop that lets apps place such panels: KDE Plasma and other wlroots-style Wayland desktops, or any X11 desktop. On GNOME (Wayland), clicking the icon opens the window instead, and the menu has the same information.
- **Right-click it** for the menu: the rates and the busiest torrents, **Show Blackbird**, **Pause all**, **Resume all**, a check for the **Alternative speed limits**, and **Quit**. Closing the window quits the app, unless **Keep running in the tray when the window closes** is on: then the window is minimised and the tray brings it back. rtorrent keeps running either way.
