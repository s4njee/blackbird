# Moving and downloading data

## Moving data

**Move data** moves a torrent's files to another folder and points rtorrent at them, without re-downloading. Blackbird only moves data inside its **download roots**: the downloads folder of the rtorrent it runs, or the folders listed in `download_roots` ([config.toml](../reference/config)). Without download roots, moving and deleting data are turned off, because Blackbird can't see the files.

## Removing

**Remove** takes a torrent out of rtorrent and leaves its data. **Remove with data** also deletes its files (Shift+Del), inside the download roots only. With `trash_dir` set, deleted data goes there instead of being removed.

## Downloading files to your computer

In the Files tab, a finished file has a download button; a multi-file torrent's folder downloads as a zip. Downloads are limited per user so a big folder can't starve the server.
