# Filters, labels, tags and views

![The list filtered to one label: its count and the matching torrents](/shots/filter-label.png)

The sidebar narrows the list by **status**, **label** and **tracker**; each entry shows its count. The filter box above the list matches names, and understands prefixes:

| Typed | Matches |
|---|---|
| `ubuntu iso` | names containing both words |
| `label:media` | torrents with that label |
| `tag:linux` | torrents with that tag |
| `tracker:archive.org` | torrents announcing to that tracker |
| `path:/srv/torrents` | torrents saved under that folder |
| `hash:86c6` | info hashes starting with that |
| `status:error` | one status |

Press `/` to jump to the filter box. Filters combine: a status, a label and typed words show only torrents matching all three.

## Labels and tags

A **label** is a torrent's one category (rtorrent stores it as `d.custom1`, as ruTorrent does, so other clients see it). Set it with **Set label** or when adding. Labels can have their own download folder and incomplete folder (Settings › Labels).

**Tags** are any number of free words per torrent (`linux, iso`), for grouping across labels. Set them with **Tags** on the toolbar.

## Status groups

Besides each status, the status list has groups that cut across them: **Completed** (every finished torrent, seeding or not), **Active** (moving data now) and **Inactive** (not moving data). The chosen filters are kept for your user, so the console opens where you left it.
